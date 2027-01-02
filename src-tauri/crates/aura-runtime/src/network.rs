//! Shared network policy for provider requests, probes, guest trials and the updater.
use crate::{desktop, diagnostics};
use reqwest::{Client, ClientBuilder, Proxy};
use serde::{Deserialize, Serialize};
use std::{sync::Mutex, time::Duration};
use url::Url;
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "lowercase", deny_unknown_fields)]
pub enum ProxySettings {
    #[default]
    System,
    Direct,
    Custom {
        url: String,
    },
}

const INVALID: &str = "请填写 HTTP、HTTPS 或 SOCKS5 代理地址，不要包含账号、密码、路径或查询参数。";

pub(crate) fn endpoint(raw: &str) -> Result<Url, String> {
    if raw.len() > 512
        || raw.contains(['@', '?', '#', '\\'])
        || raw.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return Err(INVALID.into());
    }
    let (_, address) = raw.split_once("://").ok_or(INVALID)?;
    let value = Url::parse(raw).map_err(|_| INVALID)?;
    if !matches!(value.scheme(), "http" | "https" | "socks5" | "socks5h")
        || !matches!(value.port_or_known_default(), Some(1..))
        || value.host().is_none()
        || address.strip_suffix('/').unwrap_or(address).contains('/')
        || address.trim_end_matches('/').ends_with(':')
    {
        return Err(INVALID.into());
    }
    Ok(value)
}

impl ProxySettings {
    pub fn validate(&self) -> Result<(), String> {
        if let Self::Custom { url } = self {
            endpoint(url)?;
        }
        Ok(())
    }
}

// Use Windows Internet Settings directly for split HTTP/HTTPS proxy entries.
// reqwest's automatic discovery remains the fallback when no manual proxy is enabled.
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Route {
    Direct,
    Automatic,
    Explicit {
        http: Option<Url>,
        https: Option<Url>,
        bypass: Vec<String>,
    },
}

#[cfg(windows)]
fn windows_proxy() -> Result<Option<Route>, String> {
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};
    let settings = match RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings")
    {
        Ok(key) => key,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("无法读取 Windows 系统代理。".into()),
    };
    read_manual_proxy(&settings)
}

#[cfg(windows)]
fn read_manual_proxy(settings: &winreg::RegKey) -> Result<Option<Route>, String> {
    match settings.get_value::<u32, _>("ProxyEnable") {
        Ok(0) => return Ok(None),
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("无法读取 Windows 系统代理。".into()),
    }
    let raw: String = settings
        .get_value("ProxyServer")
        .map_err(|_| "无法读取 Windows 系统代理地址。")?;
    let bypass: String = match settings.get_value("ProxyOverride") {
        Ok(value) => value,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(_) => return Err("无法读取 Windows 系统代理。".into()),
    };
    manual(&raw, &bypass).map(Some)
}

#[cfg(any(windows, test))]
fn manual(raw: &str, bypass: &str) -> Result<Route, String> {
    let parse = |value: &str| {
        let value = value.trim();
        if value.contains("://") {
            endpoint(value)
        } else {
            endpoint(&format!("http://{value}"))
        }
    };
    let (mut http, mut https) = (None, None);
    if raw.contains('=') {
        let mut socks = None;
        for field in raw.split(';') {
            if let Some((proto, server)) = field.split_once('=') {
                let server = server.trim();
                if server.is_empty() {
                    continue;
                }
                match proto.trim().to_ascii_lowercase().as_str() {
                    "http" => http = Some(parse(server)?),
                    "https" => https = Some(parse(server)?),
                    "socks" => socks = Some(server),
                    _ => {}
                }
            }
        }
        // Explicit protocol routes win, regardless of field order. For an
        // unqualified SOCKS address, keep DNS resolution on the proxy.
        if let Some(server) = socks.filter(|_| http.is_none() || https.is_none()) {
            let proxy = if server.contains("://") {
                endpoint(server)?
            } else {
                endpoint(&format!("socks5h://{server}"))?
            };
            if !matches!(proxy.scheme(), "socks5" | "socks5h") {
                return Err(INVALID.into());
            }
            http.get_or_insert_with(|| proxy.clone());
            https.get_or_insert(proxy);
        }
        if http.is_none() && https.is_none() {
            return Err("系统代理未提供 HTTP、HTTPS 或 SOCKS5 服务器。".into());
        }
    } else {
        http = Some(parse(raw)?);
        https.clone_from(&http);
    }
    Ok(Route::Explicit {
        http,
        https,
        bypass: bypass
            .split(';')
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect(),
    })
}

fn bypassed(url: &Url, pattern: &str) -> bool {
    let pattern = match pattern.split_once("://") {
        Some((scheme, rest)) if scheme == url.scheme() => rest,
        Some(_) => return false,
        None => pattern,
    };
    let host = url.host_str().unwrap_or_default();
    if pattern == "<local>" {
        return !host.contains(['.', ':']);
    }
    let mut full = host.to_ascii_lowercase();
    if pattern.contains(':') && !pattern.ends_with(']') {
        if let Some(port) = url.port_or_known_default() {
            full.push_str(&format!(":{port}"));
        }
    }
    // Match the entire host, with optional port. Do not let a partial suffix
    // match turn an unrelated Internet host into a direct connection.
    let Some((prefix, tail)) = pattern.split_once('*') else {
        return full == pattern;
    };
    let Some(rest) = full.strip_prefix(prefix) else {
        return false;
    };
    let mut pieces = tail.split('*');
    let suffix = pieces.next_back().unwrap_or_default();
    let Some(mut rest) = rest.strip_suffix(suffix) else {
        return false;
    };
    for piece in pieces.filter(|p| !p.is_empty()) {
        let Some((_, after)) = rest.split_once(piece) else {
            return false;
        };
        rest = after;
    }
    true
}

impl Route {
    /// Only an external system-proxy route can change without a config
    /// revision. Before each send we still resolve and compare the whole route.
    pub(crate) fn watches_system(&self, config: &crate::AppConfig) -> bool {
        cfg!(windows)
            && matches!(config.desktop.proxy, ProxySettings::System)
            && !matches!(self, Self::Direct)
    }

    pub(crate) fn for_service(config: &crate::AppConfig) -> Result<Self, String> {
        let direct = config.desktop.local_only
            || crate::scope::host_managed()
            || config.api_base_url.starts_with("stdio:")
            || Url::parse(&config.api_base_url).is_ok_and(|u| desktop::local(&u));
        Self::resolve(&config.desktop.proxy, direct)
    }

    pub(crate) fn uses_proxy(&self, url: &Url) -> bool {
        self.server(url).is_some()
    }

    pub(crate) fn resolve(settings: &ProxySettings, direct: bool) -> Result<Self, String> {
        if direct {
            return Ok(Self::Direct);
        }
        match settings {
            ProxySettings::Direct => Ok(Self::Direct),
            ProxySettings::Custom { url } => {
                let endpoint = endpoint(url)?;
                Ok(Self::Explicit {
                    http: Some(endpoint.clone()),
                    https: Some(endpoint),
                    bypass: vec![],
                })
            }
            ProxySettings::System => {
                #[cfg(windows)]
                if let Some(route) = windows_proxy()? {
                    return Ok(route);
                }
                Ok(Self::Automatic)
            }
        }
    }

    fn server(&self, url: &Url) -> Option<Url> {
        let Self::Explicit {
            http,
            https,
            bypass,
        } = self
        else {
            return None;
        };
        if desktop::local(url) || bypass.iter().any(|entry| bypassed(url, entry)) {
            return None;
        }
        match url.scheme() {
            "https" => https.clone(),
            "http" => http.clone(),
            _ => None,
        }
    }

    pub(crate) fn apply(&self, builder: ClientBuilder) -> ClientBuilder {
        // Keep localhost inside the loopback boundary on dual-stack and
        // single-stack machines, even when hosts/DNS has been customized.
        let builder = builder.tls_backend_native().resolve_to_addrs(
            "localhost",
            &[
                std::net::SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, 0)),
                std::net::SocketAddr::from((std::net::Ipv6Addr::LOCALHOST, 0)),
            ],
        );
        match self {
            Self::Direct => builder.no_proxy(),
            Self::Automatic => builder,
            Self::Explicit { .. } => {
                let route = self.clone();
                builder
                    .no_proxy()
                    .proxy(Proxy::custom(move |url| route.server(url)))
            }
        }
    }

    fn client(&self, timeout: Duration) -> Result<Client, String> {
        self.apply(Client::builder())
            .connect_timeout(crate::translate::CONNECT_TIMEOUT)
            .retry(reqwest::retry::never())
            .timeout(timeout)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|error| {
                diagnostics::record(diagnostics::transport_code(
                    &error,
                    Some(self),
                    diagnostics::Code::Network,
                ));
                "无法初始化网络连接".to_string()
            })
    }
}

// Reuse a pool only when the effective proxy and timeout are unchanged.
#[derive(Default)]
pub(crate) struct Clients(Mutex<Option<(Route, Duration, Client)>>);
impl Clients {
    pub(crate) fn for_service(&self, config: &crate::AppConfig) -> Result<Client, String> {
        self.routed(config).map(|(client, _)| client)
    }

    // Return the route used to construct this exact client. A second lookup
    // could observe another system proxy between validation and dispatch.
    pub(crate) fn routed(&self, config: &crate::AppConfig) -> Result<(Client, Route), String> {
        let route = Route::for_service(config)
            .inspect_err(|_| diagnostics::record(diagnostics::Code::NetworkProxy))?;
        let timeout = Duration::from_secs(desktop::timeout(&config.recipe));
        let mut pool = self.0.lock().unwrap();
        if let Some((previous, bound, client)) = pool.as_ref() {
            if *previous == route && *bound == timeout {
                return Ok((client.clone(), route));
            }
        }
        let client = route.client(timeout)?;
        *pool = Some((route.clone(), timeout, client.clone()));
        Ok((client, route))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_an_external_system_route_needs_registry_refresh() {
        let mut c = crate::AppConfig::default();
        assert_eq!(Route::Automatic.watches_system(&c), cfg!(windows));
        assert!(Route::for_service(&crate::AppConfig {
            api_base_url: "http://127.0.0.1:9000".into(),
            ..c.clone()
        })
        .is_ok_and(|route| !route.watches_system(&c)));
        c.desktop.proxy = ProxySettings::Custom {
            url: "http://127.0.0.1:9001".into(),
        };
        assert!(!Route::for_service(&c).unwrap().watches_system(&c));
        c.desktop.proxy = ProxySettings::Direct;
        assert!(!Route::for_service(&c).unwrap().watches_system(&c));
    }

    #[cfg(windows)]
    #[test]
    fn manual_windows_proxy_changes_reach_the_effective_route() {
        use winreg::{enums::HKEY_CURRENT_USER, RegKey};
        let user = RegKey::predef(HKEY_CURRENT_USER);
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = format!(r"Software\Aura-ProxyTest-{}-{nonce}", std::process::id());
        let (key, _) = user.create_subkey(&path).unwrap();
        struct Cleanup(RegKey, String);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = self.0.delete_subkey(&self.1);
            }
        }
        let _cleanup = Cleanup(user, path);
        let provider = Url::parse("https://example.test/v1").unwrap();
        let github = Url::parse("https://github.com/release").unwrap();
        assert!(read_manual_proxy(&key).unwrap().is_none());
        key.set_value("ProxyEnable", &1u32).unwrap();
        assert!(read_manual_proxy(&key).is_err());
        key.set_value("ProxyServer", &"http=one.test:8080;https=two.test:8181")
            .unwrap();
        key.set_value("ProxyOverride", &"<local>;*.internal.test")
            .unwrap();
        let initial = read_manual_proxy(&key).unwrap().unwrap();
        for url in [&provider, &github] {
            assert_eq!(
                initial.server(url).unwrap().as_str(),
                "http://two.test:8181/"
            );
        }
        assert!(initial
            .server(&Url::parse("http://repo.internal.test").unwrap())
            .is_none());
        key.set_value("ProxyOverride", &"github.com").unwrap();
        let changed = read_manual_proxy(&key).unwrap().unwrap();
        assert!(changed != initial && changed.server(&github).is_none());
        key.set_value("ProxyEnable", &"invalid").unwrap();
        assert!(read_manual_proxy(&key).is_err());
        key.set_value("ProxyEnable", &0u32).unwrap();
        assert!(read_manual_proxy(&key).unwrap().is_none());
    }

    #[test]
    fn rejects_proxy_credentials_and_paths() {
        for bad in [
            "http://u:p@host:42",
            "socks5://host",
            "https://example.org?q=x",
            "http://h/%2e%2e",
            "socks5://h:0",
            "file:///abc",
            "http://@h",
            "https://h/#x",
            "http://h:8080/foo",
            "http://h:\n42",
        ] {
            assert!(endpoint(bad).is_err(), "accepted {bad}");
        }
        for valid in [
            "socks5h://localhost:1080",
            "http://[::1]:8080",
            "https://proxy",
            "socks5://127.0.0.1:18080",
        ] {
            assert!(endpoint(valid).is_ok());
        }
    }

    #[test]
    fn windows_split_proxies_honor_bypass_and_never_proxy_loopback() {
        let route = manual(
            "http=proxy:8080;https=secure:443",
            " <local> ;*.example.org;test.net:80;10.*",
        )
        .unwrap();
        for url in [
            "http://intranet",
            "https://mail.example.org",
            "http://test.net",
            "http://10.0.0.1",
            "http://localhost",
            "http://127.0.1.1",
            "https://[::1]",
        ] {
            assert!(
                route.server(&url.parse().unwrap()).is_none(),
                "proxied {url}"
            );
        }
        assert_eq!(
            route
                .server(&"https://github.com".parse().unwrap())
                .unwrap()
                .host_str(),
            Some("secure")
        );
        assert_eq!(
            route
                .server(&"http://notexample.org".parse().unwrap())
                .unwrap()
                .port(),
            Some(8080)
        );
        assert!(matches!(
            Route::resolve(
                &ProxySettings::Custom {
                    url: "invalid".into()
                },
                true
            )
            .unwrap(),
            Route::Direct
        ));
    }

    #[tokio::test]
    async fn a_real_http_proxy_receives_only_external_traffic() {
        use wiremock::{Mock, MockServer, ResponseTemplate};
        let proxy = MockServer::start().await;
        let local = MockServer::start().await;
        Mock::given(wiremock::matchers::method("GET"))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&proxy)
            .await;
        Mock::given(wiremock::matchers::method("GET"))
            .respond_with(ResponseTemplate::new(200))
            .expect(1)
            .mount(&local)
            .await;
        let pool = Clients::default();
        let mut config = crate::AppConfig::default();
        config.desktop.proxy = ProxySettings::Custom { url: proxy.uri() };
        let (_, initial) = pool.routed(&config).unwrap();
        let (client, reused) = pool.routed(&config).unwrap();
        assert!(initial == reused);
        assert!(reused.uses_proxy(&"http://aura.invalid/test".parse().unwrap()));
        assert_eq!(
            client
                .get("http://aura.invalid/test")
                .send()
                .await
                .unwrap()
                .status(),
            204
        );
        config.desktop.local_only = true;
        config.api_base_url = local.uri();
        let (direct, route) = pool.routed(&config).unwrap();
        assert!(matches!(route, Route::Direct));
        assert_eq!(
            direct
                .get(&config.api_base_url)
                .send()
                .await
                .unwrap()
                .status(),
            200
        );
    }

    #[test]
    fn windows_socks_is_a_fallback_and_does_not_replace_protocol_entries() {
        let https: Url = "https://github.com/asset".parse().unwrap();
        let http: Url = "http://api.example.test/".parse().unwrap();
        let socks = manual("socks=127.0.0.1:1080", "<local>;*.internal").unwrap();
        for remote in [&http, &https] {
            let server = socks.server(remote).unwrap();
            assert_eq!(server.scheme(), "socks5h");
            assert_eq!(server.port(), Some(1080));
        }
        assert!(socks.server(&"http://printer".parse().unwrap()).is_none());
        assert!(socks.server(&"https://[::1]".parse().unwrap()).is_none());
        let split = manual("HTTP=office.test:8080; SOCKS=socks5://[::1]:1080;", "").unwrap();
        assert_eq!(split.server(&http).unwrap().host_str(), Some("office.test"));
        assert_eq!(split.server(&https).unwrap().scheme(), "socks5");
        assert!(manual("socks=http://wrong:80", "").is_err());
        assert!(manual("socks=user:pass@host:1234", "").is_err());
    }

    #[tokio::test]
    async fn direct_localhost_reaches_both_loopback_families_without_dns() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        for host in ["::1", "127.0.0.1"] {
            let listener = tokio::net::TcpListener::bind((host, 0)).await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let server = tokio::spawn(async move {
                let (mut stream, peer) = listener.accept().await.unwrap();
                assert!(peer.ip().is_loopback());
                let mut input = [0; 1024];
                let n = stream.read(&mut input).await.unwrap();
                assert!(input[..n].starts_with(b"GET /check HTTP/1.1"));
                stream
                    .write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
                    .await
                    .unwrap();
            });
            let route = Route::resolve(
                &ProxySettings::Custom {
                    url: "socks5://127.0.0.1:1".into(),
                },
                true,
            )
            .unwrap();
            let response = route
                .client(Duration::from_secs(4))
                .unwrap()
                .get(format!("http://localhost:{port}/check"))
                .send()
                .await;
            assert!(
                response.is_ok(),
                "localhost did not reach {host}: {response:?}"
            );
            assert_eq!(response.unwrap().status(), 204);
            server.await.unwrap();
        }
    }

    #[test]
    fn wininet_bypass_matches_scheme_port_and_multiple_wildcards() {
        let route = manual(
            "proxy:3128",
            "https://*.internal.*:443;10.*.5.*; *-api.*.example",
        )
        .unwrap();
        for u in [
            "https://w.internal.dev",
            "http://10.4.5.10",
            "http://staging-api.sales.example",
        ] {
            assert!(
                route.server(&u.parse().unwrap()).is_none(),
                "{u} should bypass"
            );
        }
        for u in [
            "https://w.internal.dev:8080",
            "http://w.internal.dev",
            "https://api.sales.example",
            "http://10.4.55.10",
        ] {
            assert!(
                route.server(&u.parse().unwrap()).is_some(),
                "{u} must use proxy"
            );
        }
    }

    #[tokio::test]
    async fn socks5h_sends_only_the_external_hostname_to_the_proxy() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let address = listener.local_addr().unwrap();
        let proxy = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut greeting = [0; 3];
            stream.read_exact(&mut greeting).await.unwrap();
            assert_eq!(greeting, [5, 1, 0]);
            stream.write_all(&[5, 0]).await.unwrap();
            let mut request = [0; 5];
            stream.read_exact(&mut request).await.unwrap();
            assert_eq!(&request[..4], &[5, 1, 0, 3]);
            let mut host = vec![0; request[4] as usize];
            stream.read_exact(&mut host).await.unwrap();
            assert_eq!(host, b"aura.invalid");
            assert_eq!(stream.read_u16().await.unwrap(), 80);
            stream
                .write_all(&[5, 0, 0, 1, 127, 0, 0, 1, 0, 80])
                .await
                .unwrap();
            let mut bytes = [0; 1024];
            let n = stream.read(&mut bytes).await.unwrap();
            assert!(bytes[..n].starts_with(b"GET /check HTTP/1.1"));
            stream
                .write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
                .await
                .unwrap();
        });
        let c = ProxySettings::Custom {
            url: format!("socks5h://{address}"),
        };
        let client = Route::resolve(&c, false)
            .unwrap()
            .client(Duration::from_secs(3))
            .unwrap();
        let response = client
            .get("http://aura.invalid/check")
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 204);
        proxy.await.unwrap();
    }
}

// The legacy updater owns its reqwest builder. Keep its concrete types out of this API.
#[derive(Clone, PartialEq, Eq)]
pub struct ResolvedRoute(Route);
impl ResolvedRoute {
    pub fn resolve(settings: &ProxySettings, direct: bool) -> Result<Self, String> {
        Route::resolve(settings, direct).map(Self)
    }
    pub fn automatic(&self) -> bool {
        self.0 == Route::Automatic
    }
    pub fn direct(&self) -> bool {
        self.0 == Route::Direct
    }
    pub fn server(&self, url: &str) -> Option<String> {
        self.0.server(&Url::parse(url).ok()?).map(Into::into)
    }
}

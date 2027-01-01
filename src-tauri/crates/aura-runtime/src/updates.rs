//! Windows standalone updates. An offer is bound to the current proxy,
//! architecture and version. Only a verified installer can be launched.
use crate::{
    diagnostics::{self, Code},
    network::{ProxySettings, Route},
    request::CancelSignal,
    scope, Runtime,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use minisign_verify::{PublicKey, Signature};
use std::{
    fs,
    io::{Read, Write},
    os::windows::fs::OpenOptionsExt,
    path::PathBuf,
    time::Duration,
};

const FEED: &str =
    "https://github.com/MapleAllen/Aura-Translation/releases/latest/download/latest.json";
const KEY:&str="dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEFEMjlFRkFGNkEzNzY2QUMKUldTc1pqZHFyKzhwcmZiQmE1UGgrMVI2Z0hwd3daVitoVjNsdHFNM2daUEVNYU40QmhmZThkR1EK";
const ARCH: &str = if cfg!(target_arch = "aarch64") {
    "arm64"
} else {
    "x64"
};
const PLATFORM: &str = if cfg!(target_arch = "aarch64") {
    "windows-aarch64"
} else {
    "windows-x86_64"
};
const LIMIT: usize = 64 * 1024 * 1024;
const CHECK: &str = "无法检查更新，请稍后重试。";
const FAILED: &str = "下载或签名验证失败，未安装更新。";
const CHANGED: &str = "代理设置已更改，请重新检查更新。";

#[derive(Clone)]
pub struct Offer {
    version: String,
    url: String,
    signature: String,
    route: Route,
}
impl Offer {
    pub fn version(&self) -> &str {
        &self.version
    }
    fn current(&self, proxy: &ProxySettings) -> bool {
        Route::resolve(proxy, false).is_ok_and(|route| route == self.route)
    }
}
pub enum ResultState {
    Current,
    Available(Offer),
    Ready(Installer),
}

fn version(text: &str) -> Option<[u16; 3]> {
    let mut parts = text.split('.');
    let mut result = [0; 3];
    for n in &mut result {
        let s = parts.next()?;
        *n = s.parse().ok()?;
        if n.to_string() != s {
            return None;
        }
    }
    parts.next().is_none().then_some(result)
}
fn parse(bytes: &[u8], installed: &str, route: Route) -> Option<ResultState> {
    let manifest: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    let offered = manifest["version"].as_str()?;
    let (base, rc) = installed
        .split_once("-rc.")
        .map_or((installed, false), |(v, _)| (v, true));
    let next = version(offered)?;
    let current = version(base)?;
    if next < current || (next == current && !rc) {
        return Some(ResultState::Current);
    }
    let asset = &manifest["platforms"][PLATFORM];
    let url=format!("https://github.com/MapleAllen/Aura-Translation/releases/download/v{offered}/Aura-Translation_{offered}_{ARCH}-setup.exe");
    let signature = asset["signature"].as_str()?;
    if asset["url"].as_str()? != url || signature.is_empty() || signature.len() > 4096 {
        return None;
    }
    Some(ResultState::Available(Offer {
        version: offered.into(),
        url,
        signature: signature.into(),
        route,
    }))
}
fn verify(data: &[u8], offer: &Offer, key: &str) -> Option<()> {
    let decode = |s: &str| String::from_utf8(STANDARD.decode(s.trim()).ok()?).ok();
    let key = PublicKey::decode(&decode(key)?).ok()?;
    let sig = Signature::decode(&decode(&offer.signature)?).ok()?;
    key.verify(data, &sig, true).ok()?;
    let mut versions = sig
        .trusted_comment()
        .split('\t')
        .filter_map(|v| v.strip_prefix("version:"));
    if versions.next() != Some(offer.version()) || versions.next().is_some() {
        return None;
    }
    // Both installers have an x86 NSIS stub. Its signed version resource
    // identifies the target payload, independently of the untrusted feed.
    let tag: Vec<u8> = format!("Aura Translation Setup ({ARCH})\0")
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    if !data.starts_with(b"MZ")
        || !data[..data.len().min(128 * 1024)]
            .windows(tag.len())
            .any(|v| v == tag)
    {
        return None;
    }
    Some(())
}
fn redirect_ok(url: &url::Url) -> bool {
    url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && matches!(
            url.host_str(),
            Some(
                "github.com"
                    | "release-assets.githubusercontent.com"
                    | "objects.githubusercontent.com"
            )
        )
}
async fn fetch(
    route: &Route,
    url: &str,
    limit: usize,
    seconds: u64,
    stage: Code,
) -> Option<Vec<u8>> {
    let report = |e: &reqwest::Error| {
        diagnostics::record(diagnostics::transport_code(e, Some(route), stage));
    };
    let client = route
        .apply(reqwest::Client::builder())
        .https_only(true)
        .user_agent("Aura-Translation-Updater")
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(seconds))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() <= 5 && redirect_ok(attempt.url()) {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
        .build()
        .inspect_err(report)
        .ok()?;
    let response = client.get(url).send().await.inspect_err(report).ok()?;
    let result = bounded(response, limit).await;
    if result.is_none() {
        diagnostics::record(stage);
    }
    result
}
async fn bounded(mut response: reqwest::Response, limit: usize) -> Option<Vec<u8>> {
    if response.status() != reqwest::StatusCode::OK
        || response
            .content_length()
            .is_some_and(|size| size > limit as u64)
    {
        return None;
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if chunk.len() > limit - bytes.len() {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    Some(bytes)
}

pub struct Installer {
    offer: Offer,
    path: PathBuf,
    launched: bool,
}
impl Installer {
    pub fn version(&self) -> &str {
        self.offer.version()
    }
    fn stage(offer: Offer, bytes: &[u8], key: &str) -> Option<Self> {
        if verify(bytes, &offer, key).is_none() {
            diagnostics::record(Code::UpdateSignature);
            return None;
        }
        let dir = scope::context().local.join("updates");
        scope::check(&dir).ok()?;
        fs::create_dir_all(&dir).ok()?;
        // A single per-user cache slot bounds disk usage across upgrades.
        let path = dir.join("aura-update.exe");
        scope::check(&path).ok()?;
        if path.try_exists().ok()? {
            fs::remove_file(&path).ok()?;
        }
        let mut file = fs::File::create_new(&path).ok()?;
        let staged = Self {
            offer,
            path,
            launched: false,
        };
        file.write_all(bytes).ok()?;
        file.sync_all().ok()?;
        Some(staged)
    }
    fn locked(&self, key: &str) -> Option<fs::File> {
        scope::check(&self.path).ok()?;
        let mut file = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&self.path)
            .ok()?;
        let mut bytes = Vec::new();
        Read::by_ref(&mut file)
            .take(LIMIT as u64 + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() > LIMIT {
            return None;
        }
        verify(&bytes, &self.offer, key)?;
        Some(file)
    }
    /// Only called after explicit exit approval, with no open input draft.
    pub fn launch(mut self, proxy: &ProxySettings) -> Result<(), &'static str> {
        if !scope::installed_standalone() || !self.offer.current(proxy) {
            return Err(CHANGED);
        }
        let _locked = self.locked(KEY).ok_or_else(|| {
            diagnostics::record(Code::UpdateSignature);
            FAILED
        })?;
        std::process::Command::new(&self.path)
            .args(["/P", "/UPDATE", "/R", "/ARGS", "--settings"])
            .spawn()
            .map_err(|_| {
                diagnostics::record(Code::UpdateInstall);
                FAILED
            })?;
        self.launched = true;
        Ok(())
    }
}

impl Drop for Installer {
    fn drop(&mut self) {
        if !self.launched && scope::check(&self.path).is_ok() {
            let _ = fs::remove_file(&self.path);
        }
    }
}

impl Runtime {
    pub fn update(
        &self,
        installed: &'static str,
        proxy: ProxySettings,
        offer: Option<Offer>,
        mut signal: CancelSignal,
        done: impl FnOnce(Result<ResultState, &'static str>) + Send + 'static,
    ) -> Result<(), &'static str> {
        if !scope::installed_standalone() {
            return Err(CHECK);
        }
        self.enqueue(async move {
            let operation = async move {
                if let Some(offer) = offer {
                    if !offer.current(&proxy) {
                        return Err(CHANGED);
                    }
                    let data = fetch(&offer.route, &offer.url, LIMIT, 180, Code::UpdateDownload)
                        .await
                        .ok_or(FAILED)?;
                    if !offer.current(&proxy) {
                        return Err(CHANGED);
                    }
                    return tokio::task::spawn_blocking(move || {
                        Installer::stage(offer, &data, KEY)
                    })
                    .await
                    .ok()
                    .flatten()
                    .map(ResultState::Ready)
                    .ok_or(FAILED);
                }
                let route = Route::resolve(&proxy, false).map_err(|_| {
                    diagnostics::record(Code::UpdateProxy);
                    CHECK
                })?;
                let data = fetch(&route, FEED, 512 * 1024, 20, Code::UpdateCheck)
                    .await
                    .ok_or(CHECK)?;
                parse(&data, installed, route).ok_or_else(|| {
                    diagnostics::record(Code::UpdateAsset);
                    CHECK
                })
            };
            tokio::select! {
                biased;
                _ = &mut signal.receiver => (),
                result = operation => done(result),
            }
        })
        .map_err(|_| CHECK)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(v: &str) -> serde_json::Value {
        let url=format!("https://github.com/MapleAllen/Aura-Translation/releases/download/v{v}/Aura-Translation_{v}_{ARCH}-setup.exe");
        serde_json::json!({"version":v,"platforms":{(PLATFORM):{"signature":"fixture","url":url}}})
    }
    #[tokio::test]
    async fn response_limits_apply_before_manifest_parsing() {
        use wiremock::{matchers::path, Mock, MockServer, ResponseTemplate};
        let server = MockServer::start().await;
        for (name, status, length, ok) in [
            ("ok", 200, 8, true),
            ("large", 200, 9, false),
            ("error", 403, 4, false),
        ] {
            Mock::given(path(format!("/{name}")))
                .respond_with(ResponseTemplate::new(status).set_body_bytes(vec![1; length]))
                .mount(&server)
                .await;
            let response = Route::Direct
                .apply(reqwest::Client::builder())
                .build()
                .unwrap()
                .get(format!("{}/{name}", server.uri()))
                .send()
                .await
                .unwrap();
            assert_eq!(bounded(response, 8).await.is_some(), ok);
        }
    }
    #[test]
    fn old_feed_identity_and_release_architecture_are_mandatory() {
        let old: serde_json::Value =
            serde_json::from_str(include_str!("../../../tauri.conf.json")).unwrap();
        assert_eq!(old["plugins"]["updater"]["pubkey"], KEY);
        assert_eq!(old["plugins"]["updater"]["endpoints"][0], FEED);
        let check =
            |m: &serde_json::Value| parse(m.to_string().as_bytes(), "1.0.0-rc.1", Route::Direct);
        assert!(matches!(
            check(&manifest("1.0.0")),
            Some(ResultState::Available(_))
        ));
        assert!(matches!(
            check(&manifest("0.4.0")),
            Some(ResultState::Current)
        ));
        for v in ["1.2.0-rc.1", "02.1.0", "4.0", "v1.0.1", "0.1.65536"] {
            assert!(check(&manifest(v)).is_none());
        }
        let mut bad = manifest("2.0.0");
        bad["platforms"][PLATFORM]["url"] = "https://example.org/setup.exe".into();
        assert!(check(&bad).is_none());
        let mut wrong = manifest("2.0.0");
        wrong["platforms"][PLATFORM]["url"] = wrong["platforms"][PLATFORM]["url"]
            .as_str()
            .unwrap()
            .replace(ARCH, "wrong")
            .into();
        assert!(check(&wrong).is_none());
        for rejected in [
            "http://github.com/",
            "https://github.com.example.org/",
            "https://user@github.com/",
            "https://localhost/",
        ] {
            assert!(!redirect_ok(&url::Url::parse(rejected).unwrap()));
        }
    }
    #[test]
    #[cfg(target_arch = "x86_64")]
    fn fixture_signature_rejects_relabeling_or_replacement_before_launch() {
        // Disposable CLI key; the fixture is a short byte string, never executable.
        let key="dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDVBQ0NDOTc4Q0M3M0NFQkQKUldTOXpuUE1lTW5NV20rTnBtNmh2OXpveWN0UFdVZFdIUnJYTWxadUJvbG9jcC9UTmNCRHNXbG0K";
        let mut bytes = b"MZ".to_vec();
        bytes.extend(
            "Aura Translation Setup (x64)\0"
                .encode_utf16()
                .flat_map(u16::to_le_bytes),
        );
        let ResultState::Available(mut offer) = parse(
            manifest("2.0.0").to_string().as_bytes(),
            "1.0.0",
            Route::Direct,
        )
        .unwrap() else {
            panic!()
        };
        offer.signature="dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVTOXpuUE1lTW5NV3JVSmwvRitxRzJRU1pRTG9mS1RBT3hGZ2l0bjZQc3lDblp4cjlCSE1pL3ZVSzFpdlRkTCszTStIZnEwRjF0VkZ0S2VTZVA0eTRFejZFWDg0Ui9hU3dJPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk4Nzc1OTg5CWZpbGU6eDY0LmV4ZQl2ZXJzaW9uOjIuMC4wClJyY1d6eHUyd3hsRVJjRk9zV0pGU203TmZEdGhVUVRlbWEyV0pTMUpGOS8yRjlSQlVNQ3BPK05tM0NnY2VuRHdLYVRnWkFCNUsyN3k4am0vV2FPZUNRPT0K".into();
        assert!(verify(&bytes, &offer, KEY).is_none());
        assert!(!offer.current(&ProxySettings::Custom {
            url: "http://localhost:8888".into()
        }));
        let staged = Installer::stage(offer.clone(), &bytes, key).unwrap();
        let path = staged.path.clone();
        assert!(staged.locked(key).is_some());
        offer.version = "3.0.0".into();
        assert!(verify(&bytes, &offer, key).is_none());
        fs::write(&path, b"modified").unwrap();
        assert!(staged.locked(key).is_none());
        drop(staged);
        assert!(!path.exists());
    }
}

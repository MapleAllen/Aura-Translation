//! Tauri updater / optional guest client adapter.
pub use aura_runtime::network::ProxySettings;
use aura_runtime::network::ResolvedRoute;
use reqwest::{ClientBuilder, Proxy};
use url::Url;
#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Route {
    Direct,
    Automatic,
    Explicit(ResolvedRoute),
}
impl Route {
    pub(crate) fn resolve(p: &ProxySettings, direct: bool) -> Result<Self, String> {
        let route = ResolvedRoute::resolve(p, direct)?;
        Ok(if route.direct() {
            Self::Direct
        } else if route.automatic() {
            Self::Automatic
        } else {
            Self::Explicit(route)
        })
    }
    pub(crate) fn uses_proxy(&self, url: &Url) -> bool {
        matches!(self,Self::Explicit(r) if r.server(url.as_str()).is_some())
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
            Self::Explicit(route) => {
                let route = route.clone();
                builder
                    .no_proxy()
                    .proxy(Proxy::custom(move |url| route.server(url.as_str())))
            }
        }
    }
}

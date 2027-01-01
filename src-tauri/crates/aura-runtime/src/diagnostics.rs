use serde::{Deserialize, Serialize};
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
#[allow(dead_code)]
pub enum Code {
    Started,
    Panic,
    FrontendError,
    FrontendRejection,
    ClipboardWrite,
    ClipboardListener,
    ForegroundListener,
    Config,
    Profiles,
    History,
    Tray,
    Window,
    Selection,
    Hotkey,
    CredentialOpen,
    CredentialRead,
    CredentialWrite,
    CredentialDelete,
    CredentialCommit,
    UpdateCheck,
    UpdateAsset,
    UpdateDownload,
    UpdateSignature,
    UpdateInstall,
    UpdateTimeout,
    UpdateTls,
    UpdateProxy,
    Network,
    NetworkTimeout,
    NetworkTls,
    NetworkProxy,
    Autostart,
    McpJob,
    Daemon,
}

static REPORT: std::sync::OnceLock<fn(Code)> = std::sync::OnceLock::new();
pub fn install(reporter: fn(Code)) {
    let _ = REPORT.set(reporter);
}
pub fn record(code: Code) {
    if let Some(f) = REPORT.get() {
        f(code)
    }
}
use std::io;
// Inspect typed errors only. Never format a URL, OS error, header, certificate
// or message. TLS can be nested inside an io::Error from the connector.
fn is_tls_error(error: &(dyn std::error::Error + 'static)) -> bool {
    let mut cause = Some(error);
    while let Some(current) = cause {
        if current.is::<native_tls::Error>() {
            return true;
        }
        if let Some(io) = current.downcast_ref::<io::Error>() {
            if let Some(inner) = io.get_ref() {
                cause = Some(inner);
                continue;
            }
        }
        cause = current.source();
    }
    false
}

pub(crate) fn transport_code(
    error: &reqwest::Error,
    route: Option<&crate::network::Route>,
    fallback: Code,
) -> Code {
    let update = matches!(fallback, Code::UpdateCheck | Code::UpdateDownload);
    if error.is_timeout() {
        if update {
            Code::UpdateTimeout
        } else {
            Code::NetworkTimeout
        }
    } else if is_tls_error(error) {
        if update {
            Code::UpdateTls
        } else {
            Code::NetworkTls
        }
    } else if error.status() == Some(reqwest::StatusCode::PROXY_AUTHENTICATION_REQUIRED)
        || (error.is_connect()
            && route.is_some_and(|r| error.url().is_some_and(|u| r.uses_proxy(u))))
    {
        if update {
            Code::UpdateProxy
        } else {
            Code::NetworkProxy
        }
    } else {
        fallback
    }
}

pub(crate) fn service_failure(error: &reqwest::Error, config: Option<&crate::AppConfig>) {
    let route = config
        .filter(|_| error.is_connect())
        .and_then(|c| crate::network::Route::for_service(c).ok());
    record(transport_code(error, route.as_ref(), Code::Network));
}

pub(crate) fn http_status(status: reqwest::StatusCode) {
    if status == reqwest::StatusCode::PROXY_AUTHENTICATION_REQUIRED {
        record(Code::NetworkProxy);
    }
}

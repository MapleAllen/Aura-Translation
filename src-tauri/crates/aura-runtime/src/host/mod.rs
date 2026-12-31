//! Private, inherited stdin/stdout of the native component owned by a host plugin.
//! Nothing listens on the network. No account secret ever crosses this boundary.
use crate::config::{AppConfig, Provider};
use crate::history::TranslationUsage;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{self, BufRead, IsTerminal, Read, Write};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc as sync, Arc, Mutex, OnceLock,
};
use tokio::sync::mpsc;
pub mod dsh;
pub use adapter::{DATA_FOLDER, PROBE_OK, ROUTE_ERROR, SECRET_ACCOUNT};
use dsh as adapter;

#[derive(Deserialize)]
pub struct Profile<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub model: &'a str,
    pub endpoint: &'a str,
}
pub static PROFILE: std::sync::LazyLock<Profile<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(adapter::JSON).expect("invalid bundled host profile")
});
pub fn validate(config: &AppConfig) -> Result<(), String> {
    if config.provider != Provider::Host
        || config.api_base_url != PROFILE.endpoint
        || config.model != PROFILE.model
        || !config.api_key.is_empty()
    {
        return Err(ROUTE_ERROR.into());
    }
    Ok(())
}
use adapter::OFFLINE;
const PROTOCOL: u8 = 2;
const FRAME_LIMIT: usize = 2 * 1024 * 1024;
const LIMIT: &str = "翻译内容超出限制，请缩短原文或术语库后重试。";
const BUSY: &str = "翻译任务过多，请稍后重试。";
static HOST: OnceLock<Host> = OnceLock::new();
static HELLO: AtomicBool = AtomicBool::new(false);
static PIPES: OnceLock<Mutex<Vec<std::thread::JoinHandle<()>>>> = OnceLock::new();

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum Command<'a> {
    Ready {
        protocol: u8,
        host: &'static str,
    },
    Probe {
        id: u32,
    },
    Translate {
        id: u32,
        instruction: &'a str,
        text: &'a str,
    },
    Cancel {
        id: u32,
    },
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
enum Event {
    Hello {
        protocol: u8,
        host: String,
    },
    Shutdown {},
    Delta {
        id: u32,
        text: String,
    },
    Done {
        id: u32,
        usage: Option<TranslationUsage>,
    },
    Error {
        id: u32,
        code: String,
    },
}

fn message(code: &str) -> &'static str {
    match code {
        "busy" => BUSY,
        "limit" => LIMIT,
        _ => adapter::message(code),
    }
}

fn read_event(input: &mut impl BufRead) -> Option<Event> {
    let mut bytes = Vec::new();
    input
        .take((FRAME_LIMIT + 1) as u64)
        .read_until(b'\n', &mut bytes)
        .ok()?;
    if bytes.pop() != Some(b'\n') {
        return None;
    }
    serde_json::from_slice(&bytes).ok()
}

struct Host {
    output: sync::SyncSender<Frame>,
    slots: Arc<tokio::sync::Semaphore>,
    ready: AtomicBool,
    closed: AtomicBool,
    requests: Mutex<HashMap<u32, mpsc::Sender<Event>>>,
    next: std::sync::atomic::AtomicU32,
}
// One permit covers the command and its eventual cancellation. Both frames
// share it until drained, so even a stalled pipe leaves room for every cancel.
type Permit = Arc<tokio::sync::OwnedSemaphorePermit>;
struct Frame {
    bytes: Vec<u8>,
    _permit: Option<Permit>,
}

struct Pending<'a> {
    host: &'a Host,
    id: u32,
    permit: Option<Permit>,
}

impl Drop for Pending<'_> {
    fn drop(&mut self) {
        // Dropping the translation future (timeout, window close or cancel)
        // must also abort the host's paid request.
        if self
            .host
            .requests
            .lock()
            .unwrap()
            .remove(&self.id)
            .is_some()
        {
            if let Some(permit) = self.permit.take() {
                let _ = self
                    .host
                    .send(Command::Cancel { id: self.id }, Some(permit));
            }
        }
    }
}

impl Host {
    fn new() -> (Self, sync::Receiver<Frame>) {
        let (output, queue) = sync::sync_channel(34);
        (
            Self {
                output,
                slots: Arc::new(tokio::sync::Semaphore::new(16)),
                ready: false.into(),
                closed: false.into(),
                requests: Mutex::new(HashMap::new()),
                next: 1.into(),
            },
            queue,
        )
    }

    fn send(&self, command: Command<'_>, permit: Option<Permit>) -> Result<(), &'static str> {
        if self.closed.load(Ordering::Acquire) {
            return Err(OFFLINE);
        }
        let mut line = serde_json::to_vec(&command).map_err(|_| OFFLINE)?;
        if line.len() > FRAME_LIMIT {
            return Err(LIMIT);
        }
        line.push(b'\n');
        self.output
            .try_send(Frame {
                bytes: line,
                _permit: permit,
            })
            .map_err(|error| match error {
                sync::TrySendError::Full(_) => BUSY,
                sync::TrySendError::Disconnected(_) => OFFLINE,
            })
    }

    fn deliver(&self, event: Event) -> bool {
        let sender = {
            let mut pending = self.requests.lock().unwrap();
            match &event {
                Event::Delta { id, .. } => pending.get(id).cloned(),
                Event::Done { id, .. } | Event::Error { id, .. } => pending.remove(id),
                Event::Hello { .. } | Event::Shutdown {} => return false,
            }
        };
        // Late frames from an abandoned window cannot reach another request.
        if let Some(sender) = sender {
            if let Err(mpsc::error::TrySendError::Full(_)) = sender.try_send(event) {
                // Fail the pipe closed: the SDK aborts every call on EOF.
                return false;
            }
        }
        true
    }

    async fn call(
        &self,
        content: Option<(&str, &str)>,
        mut emit: impl FnMut(String),
    ) -> Result<(String, Option<TranslationUsage>), String> {
        use std::sync::atomic::Ordering::Relaxed;
        let id = self
            .next
            .try_update(Relaxed, Relaxed, |v| v.checked_add(1))
            .map_err(|_| OFFLINE)?;
        let permit = Arc::new(self.slots.clone().try_acquire_owned().map_err(|_| BUSY)?);
        let (sender, mut events) = mpsc::channel(64);
        {
            let mut pending = self.requests.lock().unwrap();
            if pending.len() >= 4 {
                return Err(BUSY.into());
            }
            pending.insert(id, sender);
        }
        let mut request = Pending {
            host: self,
            id,
            permit: None,
        };
        self.send(
            match content {
                Some((instruction, text)) => Command::Translate {
                    id,
                    instruction,
                    text,
                },
                None => Command::Probe { id },
            },
            Some(permit.clone()),
        )?;
        request.permit = Some(permit);
        let mut translated = String::new();
        while let Some(event) = events.recv().await {
            match event {
                Event::Delta { text, .. } if content.is_some() => {
                    if translated.len() + text.len() > 1024 * 1024 {
                        return Err(LIMIT.into());
                    }
                    translated.push_str(&text);
                    emit(text);
                }
                Event::Done { usage, .. } => return Ok((translated, usage)),
                Event::Error { code, .. } => return Err(message(&code).into()),
                _ => break,
            }
        }
        Err(OFFLINE.into())
    }
}

pub fn attached() -> bool {
    HOST.get()
        .is_some_and(|h| !h.closed.load(Ordering::Acquire))
}

fn accepts(event: Option<Event>) -> bool {
    matches!(event, Some(Event::Hello { protocol: PROTOCOL, host }) if host == PROFILE.id)
}

pub fn handshake() -> bool {
    if std::env::args_os().nth(1).as_deref() != Some(std::ffi::OsStr::new("--aura-companion"))
        || io::stdin().is_terminal()
        || io::stdout().is_terminal()
        || !accepts(read_event(&mut io::stdin().lock()))
    {
        return false;
    }
    !HELLO.swap(true, Ordering::AcqRel)
}

pub fn attach(disconnected: impl Fn() + Clone + Send + 'static) -> io::Result<()> {
    if !HELLO.load(Ordering::Acquire) || !crate::scope::host_managed() {
        return Err(io::Error::other(OFFLINE));
    }
    let (host, output) = Host::new();
    HOST.set(host).map_err(|_| io::Error::other(OFFLINE))?;
    let host = HOST.get().unwrap();
    let failed = disconnected.clone();
    let writer_thread = std::thread::Builder::new()
        .name("aura-host-send".into())
        .spawn(move || {
            for frame in output {
                if frame.bytes.is_empty() {
                    break;
                }
                let mut writer = io::stdout().lock();
                if writer
                    .write_all(&frame.bytes)
                    .and_then(|_| writer.flush())
                    .is_err()
                {
                    let notify = !host.closed.swap(true, Ordering::AcqRel);
                    host.requests.lock().unwrap().clear();
                    if notify {
                        failed();
                    }
                    break;
                }
            }
        })?;
    let reader_thread = std::thread::Builder::new()
        .name("aura-host-receive".into())
        .spawn(move || {
            let mut input = io::stdin().lock();
            while !host.closed.load(Ordering::Acquire) {
                let Some(event) = read_event(&mut input) else {
                    break;
                };
                if !host.deliver(event) {
                    break;
                }
            }
            drop(input);
            let notify = !host.closed.swap(true, Ordering::AcqRel);
            host.requests.lock().unwrap().clear();
            if notify {
                disconnected();
            }
        })?;
    let _ = PIPES.set(Mutex::new(vec![writer_thread, reader_thread]));
    Ok(())
}

/// Called after task cancellation. Allow queued cancel frames to drain, then
/// interrupt outstanding synchronous pipe reads/writes owned by this process.
pub(crate) fn stop() {
    let (Some(host), Some(threads)) = (HOST.get(), PIPES.get()) else {
        return;
    };
    host.closed.store(true, Ordering::Release);
    host.requests.lock().unwrap().clear();
    let _ = host.output.try_send(Frame {
        bytes: Vec::new(),
        _permit: None,
    });
    let start = std::time::Instant::now();
    for thread in threads.lock().unwrap().drain(..) {
        while !thread.is_finished() && start.elapsed() < std::time::Duration::from_millis(250) {
            #[cfg(windows)]
            if thread.thread().name() == Some("aura-host-receive")
                || start.elapsed() > std::time::Duration::from_millis(100)
            {
                use std::os::windows::io::AsRawHandle;
                use windows::Win32::{Foundation::HANDLE, System::IO::CancelSynchronousIo};
                // SAFETY: the JoinHandle owns this thread handle until joined.
                let _ = unsafe { CancelSynchronousIo(HANDLE(thread.as_raw_handle())) };
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        if thread.is_finished() {
            let _ = thread.join();
        }
    }
}
pub fn ready() -> io::Result<()> {
    let host = HOST.get().ok_or_else(|| io::Error::other(OFFLINE))?;
    let _requests = host.requests.lock().unwrap();
    if host.ready.load(Ordering::Acquire) || PIPES.get().is_none() {
        return Err(io::Error::other("Already ready"));
    }
    host.send(
        Command::Ready {
            protocol: PROTOCOL,
            host: PROFILE.id,
        },
        None,
    )
    .map_err(io::Error::other)?;
    host.ready.store(true, Ordering::Release);
    Ok(())
}
pub(crate) async fn probe() -> Result<(), String> {
    let host = HOST
        .get()
        .filter(|h| h.ready.load(Ordering::Acquire))
        .ok_or(OFFLINE)?;
    tokio::time::timeout(std::time::Duration::from_secs(15), host.call(None, |_| {}))
        .await
        .map_err(|_| message("timeout"))??;
    Ok(())
}

pub(crate) async fn translate(
    config: &AppConfig,
    instruction: &str,
    text: &str,
    emit: impl FnMut(String),
) -> Result<(String, Option<TranslationUsage>), String> {
    crate::desktop::validate_service(config)?;
    validate(config)?;
    HOST.get()
        .filter(|h| h.ready.load(Ordering::Acquire))
        .ok_or(OFFLINE)?
        .call(Some((instruction, text)), emit)
        .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    use std::sync::Arc;
    use std::time::Duration;

    #[test]
    fn host_requires_a_private_parent_and_rejects_keys_or_routes() {
        let mut config = AppConfig {
            provider: Provider::Host,
            api_base_url: PROFILE.endpoint.into(),
            model: PROFILE.model.into(),
            ..Default::default()
        };
        assert_eq!(serde_json::to_value(&config.provider).unwrap(), PROFILE.id);
        assert_eq!(config.provider.as_str(), PROFILE.id);
        assert_eq!(config.provider.default_base_url(), PROFILE.endpoint);
        assert!(!config.provider.supports_key());
        assert!(validate(&config).is_ok());
        assert!(crate::desktop::validate_service(&config).is_err());
        config.desktop.local_only = true;
        assert!(crate::desktop::validate_service(&config)
            .unwrap_err()
            .contains("本机"));
        config.api_key = "not-a-real-key".into();
        assert!(validate(&config).is_err());
        config.api_key.clear();
        config.api_base_url = "http://localhost:1234".into();
        assert!(validate(&config).is_err());
        config.api_base_url = PROFILE.endpoint.into();
        config.model = "deepseek-pro".into();
        assert!(validate(&config).is_err());
        assert!(crate::translate::provider_headers(&Provider::Host, "").is_err());
    }

    #[test]
    fn host_shutdown_ends_the_reader_even_while_the_pipe_is_open() {
        let (host, _) = Host::new();
        let mut input = &b"{\"type\":\"shutdown\"}\n{\"type\":\"done\",\"id\":1}\n"[..];
        let event = read_event(&mut input).unwrap();
        assert!(matches!(event, Event::Shutdown {}));
        assert!(!host.deliver(event));
        assert!(!input.is_empty());
    }

    #[test]
    fn host_frames_are_bounded_and_error_messages_are_closed() {
        let frame = |id: &str, protocol: u8| {
            let line = format!(
                "{}\n",
                json!({ "type": "hello", "host": id, "protocol": protocol })
            );
            read_event(&mut line.as_bytes())
        };
        assert!(accepts(frame(PROFILE.id, PROTOCOL)));
        assert!(!accepts(frame("other", PROTOCOL)));
        assert!(!accepts(frame(PROFILE.id, PROTOCOL - 1)));
        assert!(read_event(&mut &b"{\"type\":\"done\",\"id\":1}"[..]).is_none());
        assert!(read_event(
            &mut &b"{\"type\":\"hello\",\"host\":\"dsh\",\"protocol\":2,\"model\":\"other\"}\n"[..]
        )
        .is_none());
        let bytes = vec![b' '; FRAME_LIMIT + 2];
        assert!(read_event(&mut &bytes[..]).is_none());
        assert!(!message("confidential").contains("confidential"));
    }

    fn receive(rx: &sync::Receiver<Frame>) -> Value {
        serde_json::from_slice(&rx.recv_timeout(Duration::from_secs(3)).unwrap().bytes).unwrap()
    }

    #[tokio::test]
    async fn host_streams_only_matching_text_and_accounts_for_usage() {
        let (host, rx) = Host::new();
        let host = Arc::new(host);
        let route = host.clone();
        let worker = std::thread::spawn(move || {
            assert_eq!(
                receive(&rx),
                json!({
                    "type": "translate", "id": 1, "instruction": "glossary\ncat=猫", "text": "cat\n🐈"
                })
            );
            route.deliver(Event::Delta {
                id: 44,
                text: "unrelated".into(),
            });
            route.deliver(Event::Delta {
                id: 1,
                text: "猫".into(),
            });
            route.deliver(Event::Delta {
                id: 1,
                text: "🐈".into(),
            });
            route.deliver(Event::Done {
                id: 1,
                usage: Some(TranslationUsage {
                    prompt_tokens: 7,
                    completion_tokens: 2,
                    total_tokens: 9,
                }),
            });
            assert_eq!(receive(&rx), json!({ "type": "probe", "id": 2 }));
            route.deliver(Event::Error {
                id: 2,
                code: "account".into(),
            });
        });
        let mut chunks = vec![];
        let result = host
            .call(Some(("glossary\ncat=猫", "cat\n🐈")), |part| {
                chunks.push(part)
            })
            .await
            .unwrap();
        assert_eq!(result.0, "猫🐈");
        assert_eq!(result.1.unwrap().total_tokens, 9);
        assert_eq!(chunks, ["猫", "🐈"]);
        assert_eq!(
            host.call(None, |_| {}).await.unwrap_err(),
            message("account")
        );
        worker.join().unwrap();
    }

    #[tokio::test]
    async fn host_never_wraps_or_reuses_exhausted_request_ids() {
        let (mut host, queue) = Host::new();
        *host.next.get_mut() = u32::MAX;
        assert_eq!(host.call(None, |_| {}).await.unwrap_err(), OFFLINE);
        assert_eq!(*host.next.get_mut(), u32::MAX);
        assert!(host.requests.get_mut().unwrap().is_empty());
        assert!(queue.try_recv().is_err());
    }

    #[tokio::test]
    async fn saturated_output_still_carries_every_accepted_cancellation() {
        let (host, rx) = Host::new();
        let mut held = Box::pin(host.call(None, |_| {}));
        assert!(futures_util::poll!(&mut held).is_pending());
        for _ in 0..40 {
            let mut task = Box::pin(host.call(None, |_| {}));
            if futures_util::poll!(&mut task).is_ready() {
                break;
            }
        }
        drop(held);
        let frames = rx
            .try_iter()
            .map(|v| serde_json::from_slice::<Value>(&v.bytes).unwrap())
            .collect::<Vec<_>>();
        assert!(frames.iter().any(|v| v == &json!({"type":"cancel","id":1})));
        assert_eq!(
            frames.iter().filter(|v| v["type"] == "probe").count(),
            frames.iter().filter(|v| v["type"] == "cancel").count()
        );
    }
    #[tokio::test]
    async fn host_cancellation_removes_request_and_aborts_host() {
        let (host, rx) = Host::new();
        let mut request = Box::pin(host.call(Some(("translate", "original")), |_| {}));
        assert!(futures_util::poll!(&mut request).is_pending());
        assert_eq!(receive(&rx)["type"], "translate");
        drop(request);
        assert_eq!(receive(&rx), json!({ "type": "cancel", "id": 1 }));
        assert!(host.requests.lock().unwrap().is_empty());
        assert!(host.deliver(Event::Done { id: 1, usage: None }));
    }
}

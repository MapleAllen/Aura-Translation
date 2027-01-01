#[cfg(any(test, feature = "test-support"))]
use crate::scope;
use crate::RuntimeScope;
use std::{
    future::Future,
    sync::{mpsc, Arc, Mutex},
    thread,
    time::Duration,
};
use tokio::{runtime::Builder, sync::oneshot, task::JoinSet};

type Task = std::pin::Pin<Box<dyn Future<Output = ()> + Send>>;

pub struct Runtime {
    pub(crate) clients: Arc<crate::network::Clients>,
    queue: tokio::sync::mpsc::Sender<Task>,
    worker: Mutex<Option<Worker>>,
    accepting: Arc<std::sync::atomic::AtomicBool>,
}
struct Worker {
    stop: oneshot::Sender<()>,
    thread: thread::JoinHandle<()>,
    stopped: mpsc::Receiver<()>,
}

impl Runtime {
    pub fn start(scope: RuntimeScope) -> Result<Self, String> {
        scope.bind()?;
        Self::launch()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn isolated() -> Result<Self, String> {
        Self::launch()
    }

    fn launch() -> Result<Self, String> {
        let (queue, mut rx) = tokio::sync::mpsc::channel::<Task>(32);
        let (stop, mut stopping) = oneshot::channel();
        let (done, stopped) = mpsc::channel();
        let (init, ready) = mpsc::sync_channel(1);
        let accepting = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let live = accepting.clone();
        #[cfg(any(test, feature = "test-support"))]
        let ctx = scope::context();
        let worker = thread::Builder::new()
            .name("aura-runtime".into())
            .spawn(move || {
                let mut builder = Builder::new_current_thread();
                #[cfg(any(test, feature = "test-support"))]
                {
                    scope::inherit(ctx.clone());
                    builder.on_thread_start(move || scope::inherit(ctx.clone()));
                }
                let Ok(rt) = builder.enable_all().max_blocking_threads(4).build() else {
                    return;
                };
                let _ = init.send(());
                rt.block_on(async {
                    let mut tasks = JoinSet::new();
                    loop {
                        tokio::select! {
                            biased;
                            _ = &mut stopping => break,
                            Some(_) = tasks.join_next(), if !tasks.is_empty() => (),
                            next = rx.recv(), if tasks.len() < 16 => {
                                let Some(task) = next else { break };
                                tasks.spawn(task);
                            }
                        }
                    }
                    live.store(false, std::sync::atomic::Ordering::Release);
                    rx.close();
                    drop(rx);
                    tasks.shutdown().await;
                });
                #[cfg(feature = "dsh")]
                crate::host::stop();
                rt.shutdown_timeout(Duration::from_millis(900));
                let _ = done.send(());
            })
            .map_err(|_| "Cannot start Aura runtime")?;
        ready
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| "Runtime startup failed")?;
        Ok(Self {
            clients: Default::default(),
            queue,
            worker: Mutex::new(Some(Worker {
                stop,
                thread: worker,
                stopped,
            })),
            accepting,
        })
    }

    pub(crate) fn enqueue(
        &self,
        task: impl Future<Output = ()> + Send + 'static,
    ) -> Result<(), String> {
        if !self.accepting.load(std::sync::atomic::Ordering::Acquire) {
            return Err("Runtime stopped".into());
        }
        self.queue
            .try_send(Box::pin(task))
            .map_err(|_| "Runtime busy or stopped".into())
    }

    async fn call<T: Send + 'static>(
        &self,
        op: impl Future<Output = Result<T, String>> + Send + 'static,
    ) -> Result<T, String> {
        let (tx, rx) = oneshot::channel();
        self.enqueue(async move {
            let mut tx = tx;
            tokio::select! {biased; _=tx.closed()=>(), value=op=>{let _=tx.send(value);}}
        })?;
        rx.await.map_err(|_| "Runtime stopped")?
    }
    pub async fn sample(
        &self,
        config: crate::AppConfig,
    ) -> Result<crate::translate::TrialTranslationResult, String> {
        let pool = self.clients.clone();
        self.call(async move {
            let client = pool.for_service(&config)?;
            Ok(crate::translate::translate_setup_sample(&client, &config).await)
        })
        .await
    }
    pub async fn probe(
        &self,
        config: crate::AppConfig,
    ) -> Result<crate::readiness::ProviderProbeResult, String> {
        let pool = self.clients.clone();
        self.call(async move {
            let client = pool.for_service(&config)?;
            Ok(crate::readiness::probe_provider(&client, &config).await)
        })
        .await
    }
    #[cfg(feature = "dsh")]
    pub fn probe_host(
        &self,
        config: crate::AppConfig,
        complete: impl FnOnce(bool) + Send + 'static,
    ) -> Result<(), String> {
        crate::desktop::validate_service(&config)?;
        crate::host::validate(&config)?;
        self.enqueue(async move { complete(crate::host::probe().await.is_ok()) })
    }
    pub async fn discover(
        &self,
        draft: crate::AppConfig,
        saved: crate::AppConfig,
    ) -> Result<Vec<String>, String> {
        self.call(async move { crate::desktop::discover(draft, &saved).await })
            .await
    }

    /// Check a reviewed draft without publishing it to desktop listeners.
    /// Dropping the operation on cancellation also releases an MCP session.
    #[cfg(feature = "standalone")]
    pub fn check_connection(
        &self,
        draft: crate::AppConfig,
        saved: crate::AppConfig,
        sample: bool,
        mut cancel: crate::request::CancelSignal,
        current: impl Fn() -> bool + Send + 'static,
        complete: impl FnOnce(Result<crate::ConnectionResult, String>) + Send + 'static,
    ) -> Result<(), String> {
        let pool = self.clients.clone();
        self.enqueue(async move {
            let check = async move {
                if !current() {
                    return Err("记录或配置已变更，请取消后重试。".into());
                }
                crate::secrets::check_destination(&draft, &saved)?;
                crate::desktop::validate_service(&draft)?;
                // A provider can echo request headers in a model id or sample.
                // Never pass those back to the form or the persisted model cache.
                let key = draft.api_key.trim().to_owned();
                let safe = |value: &str| key.is_empty() || !value.contains(&key);
                if sample {
                    let client = pool.for_service(&draft)?;
                    let result = crate::translate::translate_setup_sample(&client, &draft).await;
                    return result
                        .translated_text
                        .filter(|text| safe(text))
                        .map(crate::ConnectionResult::Sample)
                        .ok_or(result.message);
                }
                let mut models = crate::desktop::discover(draft, &saved).await?;
                models.retain(|model| safe(model));
                Ok(crate::ConnectionResult::Models(models))
            };
            tokio::select! {
                biased;
                _ = &mut cancel.receiver => (),
                result = check => complete(result),
            }
        })
    }

    pub fn shutdown(&self) -> Result<(), String> {
        self.accepting
            .store(false, std::sync::atomic::Ordering::Release);
        if let Some(worker) = self.worker.lock().unwrap().take() {
            let _ = worker.stop.send(());
            worker
                .stopped
                .recv_timeout(Duration::from_secs(2))
                .map_err(|_| "Runtime shutdown timed out")?;
            worker.thread.join().map_err(|_| "Runtime failed")?;
        }
        Ok(())
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        let _ = self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn nested_caller_isolated_worker_and_bounded_exit() {
        let rt = Runtime::isolated().unwrap();
        let (tx, rx) = oneshot::channel();
        let original = scope::context();
        rt.enqueue(async move {
            let ctx = tokio::task::spawn_blocking(scope::context).await.unwrap();
            tx.send(Arc::ptr_eq(&ctx, &scope::context()) && Arc::ptr_eq(&ctx, &original))
                .unwrap();
            std::future::pending::<()>().await;
        })
        .unwrap();
        assert!(rx.await.unwrap());
        rt.shutdown().unwrap();
        assert!(rt.enqueue(async {}).is_err());
        rt.shutdown().unwrap();
    }
}

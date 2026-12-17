//! Asynchronous delivery of narrative requests (ADR 0002 §1).
//!
//! The UI thread stays synchronous: it records a request with
//! `GameSession::begin_narrative`, hands it to [`NarrativeWorker::submit`],
//! keeps polling input, and picks the response up with
//! [`NarrativeWorker::try_recv`] to complete it on its own thread. No lock or
//! transaction is held while a provider works. The worker owns a small Tokio
//! runtime, caps concurrency with a semaphore, applies a timeout per request,
//! retries transient failures a bounded number of times and aborts on demand.

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use dungeon404_application::NarrativeProvider;
use dungeon404_domain::RequestId;
use dungeon404_narrative::{NarrativePurpose, NarrativeRequest, ProviderError, ProviderResponse};
use tokio::runtime::Runtime;
use tokio::sync::Semaphore;
use tokio::task::JoinHandle;

pub type ProviderFuture<'a> =
    Pin<Box<dyn Future<Output = Result<ProviderResponse, ProviderError>> + Send + 'a>>;

/// The provider port as seen by the worker. Network adapters implement it
/// natively; synchronous providers are wrapped in [`BlockingProvider`].
pub trait AsyncNarrativeProvider: Send + Sync {
    fn name(&self) -> &str;
    fn generate(&self, request: NarrativeRequest) -> ProviderFuture<'_>;
}

/// Runs a synchronous provider on Tokio's blocking pool.
pub struct BlockingProvider<P> {
    inner: Arc<P>,
}

impl<P> BlockingProvider<P> {
    pub fn new(provider: P) -> Self {
        Self {
            inner: Arc::new(provider),
        }
    }
}

impl<P: NarrativeProvider + Send + Sync + 'static> AsyncNarrativeProvider for BlockingProvider<P> {
    fn name(&self) -> &str {
        self.inner.name()
    }

    fn generate(&self, request: NarrativeRequest) -> ProviderFuture<'_> {
        let provider = Arc::clone(&self.inner);
        Box::pin(async move {
            tokio::task::spawn_blocking(move || provider.generate(request))
                .await
                .unwrap_or_else(|e| {
                    Err(ProviderError::Unavailable(format!(
                        "provider task failed: {e}"
                    )))
                })
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkerConfig {
    pub max_concurrent: usize,
    /// Per attempt, for ordinary beats.
    pub timeout: Duration,
    /// Per attempt, for floor preparation (larger output).
    pub floor_timeout: Duration,
    /// Extra attempts after a transient failure.
    pub transient_retries: u8,
}

impl Default for WorkerConfig {
    fn default() -> Self {
        Self {
            max_concurrent: 2,
            timeout: Duration::from_secs(30),
            floor_timeout: Duration::from_secs(90),
            transient_retries: 1,
        }
    }
}

/// A finished request: the response (or failure) for `request_id`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Delivery {
    pub request_id: RequestId,
    pub response: Result<ProviderResponse, ProviderError>,
}

pub struct NarrativeWorker {
    runtime: Option<Runtime>,
    provider: Arc<dyn AsyncNarrativeProvider>,
    permits: Arc<Semaphore>,
    config: WorkerConfig,
    tx: mpsc::Sender<Delivery>,
    rx: mpsc::Receiver<Delivery>,
    tasks: BTreeMap<RequestId, JoinHandle<()>>,
}

impl NarrativeWorker {
    pub fn new(
        provider: Arc<dyn AsyncNarrativeProvider>,
        config: WorkerConfig,
    ) -> std::io::Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("dungeon404-narrative")
            .enable_time()
            .build()?;
        let (tx, rx) = mpsc::channel();
        Ok(Self {
            runtime: Some(runtime),
            provider,
            permits: Arc::new(Semaphore::new(config.max_concurrent.max(1))),
            config,
            tx,
            rx,
            tasks: BTreeMap::new(),
        })
    }

    pub fn provider_name(&self) -> &str {
        self.provider.name()
    }

    /// Requests submitted and not yet delivered or aborted.
    pub fn in_flight(&self) -> usize {
        self.tasks.len()
    }

    /// Start generating `request` in the background.
    pub fn submit(&mut self, request: NarrativeRequest) {
        let Some(runtime) = &self.runtime else {
            return;
        };
        let id = request.request_id.clone();
        let provider = Arc::clone(&self.provider);
        let permits = Arc::clone(&self.permits);
        let tx = self.tx.clone();
        let timeout = if request.purpose == NarrativePurpose::FloorPreparation {
            self.config.floor_timeout
        } else {
            self.config.timeout
        };
        let retries = self.config.transient_retries;
        tracing::debug!(request = %id, purpose = request.purpose.label(), "narrative request submitted");
        let handle = runtime.spawn(async move {
            let Ok(_permit) = permits.acquire_owned().await else {
                return;
            };
            let mut attempt = 0u8;
            let response = loop {
                let result =
                    match tokio::time::timeout(timeout, provider.generate(request.clone())).await {
                        Ok(r) => r,
                        Err(_) => Err(ProviderError::Timeout),
                    };
                match &result {
                    Err(e) if e.is_transient() && attempt < retries => {
                        attempt += 1;
                        let error = crate::logging::redact(&e.to_string(), &[]);
                        tracing::info!(request = %request.request_id, attempt, %error, "transient provider failure; retrying");
                    }
                    _ => break result,
                }
            };
            // The receiver is gone only when the worker was dropped.
            let _ = tx.send(Delivery {
                request_id: request.request_id,
                response,
            });
        });
        self.tasks.insert(id, handle);
    }

    /// A finished request, if any. Never blocks.
    pub fn try_recv(&mut self) -> Option<Delivery> {
        let d = self.rx.try_recv().ok()?;
        self.tasks.remove(&d.request_id);
        Some(d)
    }

    /// Wait up to `timeout` for a finished request (tests and headless use).
    pub fn recv_timeout(&mut self, timeout: Duration) -> Option<Delivery> {
        let d = self.rx.recv_timeout(timeout).ok()?;
        self.tasks.remove(&d.request_id);
        Some(d)
    }

    /// Stop working on `id`; a late result is never delivered.
    pub fn abort(&mut self, id: &RequestId) {
        if let Some(h) = self.tasks.remove(id) {
            h.abort();
            tracing::debug!(request = %id, "narrative request aborted");
        }
    }

    pub fn abort_all(&mut self) {
        for (_, h) in std::mem::take(&mut self.tasks) {
            h.abort();
        }
        // Drop anything that finished in the meantime.
        while self.rx.try_recv().is_ok() {}
    }
}

impl Drop for NarrativeWorker {
    fn drop(&mut self) {
        self.abort_all();
        if let Some(rt) = self.runtime.take() {
            // Blocking provider threads cannot be interrupted; don't wait.
            rt.shutdown_background();
        }
    }
}

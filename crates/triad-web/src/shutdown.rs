//! Stopping a server that has live views open.
//!
//! A live view is an SSE response that does not end while the browser tab is open. `axum::serve`
//! waits for every connection during graceful shutdown, so a future that only listens for one
//! Ctrl-C never finishes, and a second Ctrl-C does nothing because that future already resolved.
//!
//! [`WebApp::shutdown_handle`](crate::WebApp::shutdown_handle) is the signal those streams watch.
//! [`shutdown_signal`] resolves on the first Ctrl-C or SIGTERM and triggers it. It may then end
//! the process: a second signal exits immediately, and [`SHUTDOWN_GRACE`] later exits if
//! connections or cleanup are still running. `process::exit` skips destructors.

use std::time::Duration;

use tokio::sync::watch;

/// How long [`shutdown_signal`] waits after the first signal before exiting the process.
///
/// The clock starts when the signal arrives, so cleanup after `axum::serve` returns shares this
/// budget. [`shutdown_signal_for`] takes a different duration. 25 seconds leaves room inside a
/// 30 second orchestrator stop.
pub const SHUTDOWN_GRACE: Duration = Duration::from_secs(25);

/// Tells every live stream of one [`WebApp`](crate::WebApp) to end.
///
/// Clone it: the app and [`shutdown_signal`] share one signal. [`trigger`](Self::trigger) is what
/// a test calls instead of sending Ctrl-C.
///
/// ```
/// use triad_web::Shutdown;
///
/// let shutdown = Shutdown::new();
/// assert!(!shutdown.is_triggered());
/// shutdown.trigger();
/// assert!(shutdown.is_triggered());
/// ```
#[derive(Clone, Debug)]
pub struct Shutdown {
    tx: watch::Sender<bool>,
}

impl Default for Shutdown {
    fn default() -> Self {
        Self::new()
    }
}

impl Shutdown {
    /// A signal that has not fired.
    #[must_use]
    pub fn new() -> Self {
        let (tx, _) = watch::channel(false);
        Self { tx }
    }

    /// End every live stream watching this signal.
    ///
    /// The value sticks, so a stream that connects after this still ends at once. `watch::send`
    /// would drop it when nothing is listening yet.
    pub fn trigger(&self) {
        self.tx.send_replace(true);
    }

    /// Whether [`trigger`](Self::trigger) has run.
    #[must_use]
    pub fn is_triggered(&self) -> bool {
        *self.tx.borrow()
    }

    /// Resolves when [`trigger`](Self::trigger) has run.
    ///
    /// Pass this to `axum::serve(...).with_graceful_shutdown(...)` in tests. Production code uses
    /// [`shutdown_signal`], which also handles a second Ctrl-C.
    pub async fn cancelled(&self) {
        let mut rx = self.subscribe();
        if *rx.borrow() {
            return;
        }
        loop {
            if rx.changed().await.is_err() {
                return;
            }
            if *rx.borrow() {
                return;
            }
        }
    }

    pub(crate) fn subscribe(&self) -> watch::Receiver<bool> {
        self.tx.subscribe()
    }
}

/// Resolves on the first Ctrl-C or SIGTERM, after [`Shutdown::trigger`].
///
/// The grace period is [`SHUTDOWN_GRACE`]. See [`shutdown_signal_for`].
///
/// ```no_run
/// use std::sync::Arc;
///
/// use bank::Account;
/// use triad_runtime::{MemoryStore, Runtime};
/// use triad_web::maud::html;
/// use triad_web::{Feature, WebApp};
///
/// # async fn run() -> std::io::Result<()> {
/// let runtime = Arc::new(Runtime::new(&bank::app(), MemoryStore::new()));
/// let web = WebApp::new(runtime).feature(Feature::<Account, _>::new(|view| {
///     html! { p { (view.state.balance_cents) } }
/// }));
/// let shutdown = web.shutdown_handle();
/// let listener = tokio::net::TcpListener::bind("127.0.0.1:3000").await?;
/// axum::serve(listener, web.build())
///     .with_graceful_shutdown(triad_web::shutdown_signal(shutdown))
///     .await
/// # }
/// ```
pub async fn shutdown_signal(shutdown: Shutdown) {
    shutdown_signal_for(shutdown, SHUTDOWN_GRACE).await;
}

/// [`shutdown_signal`] with an explicit grace period.
///
/// **This function may end the process.** After the first Ctrl-C or SIGTERM it triggers
/// `shutdown` and returns, so `axum::serve` can finish. A task keeps running:
///
/// - a second Ctrl-C or SIGTERM calls [`std::process::exit`] immediately (130 for SIGINT, 143
///   for SIGTERM);
/// - when `grace` elapses, it exits with the code of the *first* signal.
///
/// `process::exit` skips destructors, including a tracing guard, an outbox relay and a pool.
/// The grace clock starts when the signal arrives, so cleanup after `serve` returns shares that
/// budget. When `serve` and `main` finish first, the task is dropped and the process exits 0.
///
/// On Windows only Ctrl-C is handled. `ctrl_c` can be awaited again, so a second press is seen.
/// Console close and service stop are not.
pub async fn shutdown_signal_for(shutdown: Shutdown, grace: Duration) {
    match Listeners::install() {
        Ok(mut listeners) => {
            let first = listeners.recv().await;
            tracing::info!(signal = first.name(), "shutting down");
            shutdown.trigger();
            tokio::spawn(async move {
                tokio::select! {
                    second = listeners.recv() => {
                        tracing::warn!(signal = second.name(), code = second.code(), "second signal, exiting");
                        std::process::exit(second.code());
                    }
                    _ = tokio::time::sleep(grace) => {
                        tracing::warn!(
                            signal = first.name(),
                            code = first.code(),
                            grace_secs = grace.as_secs(),
                            "shutdown grace elapsed, exiting"
                        );
                        std::process::exit(first.code());
                    }
                }
            });
        }
        Err(error) => {
            tracing::warn!(%error, "signal handlers were not installed; waiting for Ctrl-C only");
            let _ = tokio::signal::ctrl_c().await;
            tracing::info!(signal = "sigint", "shutting down");
            shutdown.trigger();
            tokio::spawn(async move {
                tokio::time::sleep(grace).await;
                tracing::warn!(
                    code = 130,
                    grace_secs = grace.as_secs(),
                    "shutdown grace elapsed, exiting"
                );
                std::process::exit(130);
            });
        }
    }
}

/// Which signal asked the process to stop.
#[derive(Clone, Copy, Debug)]
enum Caught {
    /// SIGINT, status 130.
    Interrupt,
    /// SIGTERM, status 143.
    Terminate,
}

impl Caught {
    fn code(self) -> i32 {
        match self {
            Self::Interrupt => 130,
            Self::Terminate => 143,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Interrupt => "sigint",
            Self::Terminate => "sigterm",
        }
    }
}

/// Ctrl-C and SIGTERM, as a stream that can fire more than once.
struct Listeners {
    #[cfg(unix)]
    interrupt: tokio::signal::unix::Signal,
    #[cfg(unix)]
    terminate: tokio::signal::unix::Signal,
    #[cfg(not(unix))]
    _private: (),
}

impl Listeners {
    fn install() -> std::io::Result<Self> {
        #[cfg(unix)]
        {
            use tokio::signal::unix::{SignalKind, signal};
            Ok(Self {
                interrupt: signal(SignalKind::interrupt())?,
                terminate: signal(SignalKind::terminate())?,
            })
        }
        #[cfg(not(unix))]
        {
            // `ctrl_c` may be awaited more than once. The second wait, in the spawned task,
            // sees another Ctrl-C. Windows console-close and service-stop are not handled.
            Ok(Self { _private: () })
        }
    }

    async fn recv(&mut self) -> Caught {
        #[cfg(unix)]
        {
            tokio::select! {
                result = self.interrupt.recv() => {
                    if result.is_none() {
                        std::future::pending::<()>().await;
                    }
                    Caught::Interrupt
                }
                result = self.terminate.recv() => {
                    if result.is_none() {
                        std::future::pending::<()>().await;
                    }
                    Caught::Terminate
                }
            }
        }
        #[cfg(not(unix))]
        {
            let _ = tokio::signal::ctrl_c().await;
            Caught::Interrupt
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn trigger_wakes_cancelled() {
        let shutdown = Shutdown::new();
        let waiting = shutdown.clone();
        let task = tokio::spawn(async move { waiting.cancelled().await });
        shutdown.trigger();
        tokio::time::timeout(Duration::from_secs(1), task)
            .await
            .expect("cancelled resolved")
            .unwrap();
        assert!(shutdown.is_triggered());
    }
}

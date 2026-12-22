//! `NetworkConnection` (`net_connection.cpp`): the singleton asio
//! `io_service` and its worker thread.
//!
//! In the original every live socket (client resolver/socket, server
//! acceptor/peers) is constructed on this one service, and the worker
//! loops `run_one()` + `reset()` until `stop()`. The Rust sessions run
//! on their own `std::net` threads instead, so nothing here drives a
//! socket; what is ported is the service lifecycle itself, whose
//! observable quirks the callers depend on:
//!
//! - `start()` on an already-started service returns `true` while it
//!   runs, but `false` once `stop()` has begun and the worker has not
//!   been joined yet — the "The previous connection has not been
//!   terminated yet." path in `LiveClient::connect` /
//!   `LiveServer::bind`.
//! - A handler that throws kills the worker (the original catches
//!   `std::exception` around the loop, prints it, and the thread
//!   exits with `stopped` still false), so a later `start()` still
//!   returns `true` although nothing will ever run; only `stop()`
//!   (join + delete service) makes a fresh `start()` possible.
//! - `stop()` with no service is a no-op; otherwise it stops the
//!   service (queued handlers never run), joins the worker — a
//!   handler already running finishes first — and deletes the
//!   service, after which `start()` creates a new one.
//! - `get_service()` before `start()` dereferences null in the
//!   original; here [`NetworkConnection::post`] simply returns
//!   `false` and drops the handler, as posting to a stopped/deleted
//!   service never runs it either.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;
use std::sync::{Mutex, OnceLock};
use std::thread::JoinHandle;

type Handler = Box<dyn FnOnce() + Send + 'static>;

#[derive(Default)]
struct Inner {
    /// The service exists (`service != nullptr`).
    has_service: bool,
    stopped: bool,
    /// Worker handle while it is joinable; taken by `stop()` to join
    /// outside the lock, with `joining` keeping the original's
    /// joinable-until-joined window visible to `start()`.
    thread: Option<JoinHandle<()>>,
    joining: bool,
    queue: Option<Sender<Handler>>,
    /// This generation's `service->stop()` flag, checked by the
    /// worker before each handler so queued ones never run.
    stop_requested: Option<Arc<AtomicBool>>,
}

/// The io_service singleton. Construct directly for an isolated
/// service (tests), or use [`NetworkConnection::instance`].
#[derive(Default)]
pub struct NetworkConnection {
    inner: Mutex<Inner>,
}

impl NetworkConnection {
    pub fn new() -> Self {
        Self::default()
    }

    /// `getInstance()`: the one process-wide connection.
    pub fn instance() -> &'static NetworkConnection {
        static INSTANCE: OnceLock<NetworkConnection> = OnceLock::new();
        INSTANCE.get_or_init(NetworkConnection::new)
    }

    /// `start()`: spawn the worker on first use; see the module docs
    /// for the already-started answers.
    pub fn start(&self) -> bool {
        let mut inner = self.inner.lock().unwrap();
        if inner.thread.is_some() || inner.joining {
            return !inner.stopped;
        }
        inner.stopped = false;
        inner.has_service = true;
        let (sender, receiver) = channel::<Handler>();
        inner.queue = Some(sender);
        let stop_requested = Arc::new(AtomicBool::new(false));
        inner.stop_requested = Some(Arc::clone(&stop_requested));
        inner.thread = Some(std::thread::spawn(move || {
            // `while (!stopped) { run_one(); reset(); }`: one handler
            // at a time, in post order; the channel closing is
            // `service->stop()` waking `run_one` with nothing to do.
            while let Ok(handler) = receiver.recv() {
                if stop_requested.load(Ordering::SeqCst) {
                    continue; // destroyed unrun, as on service stop
                }
                if catch_unwind(AssertUnwindSafe(handler)).is_err() {
                    // The original prints the exception and the
                    // thread exits, `stopped` still false.
                    eprintln!("NetworkConnection: handler panicked, worker thread exiting");
                    break;
                }
            }
        }));
        true
    }

    /// `stop()`: no-op without a service; otherwise stop, join the
    /// worker and delete the service. Safe to call twice, and from
    /// a handler it would deadlock joining itself exactly as the
    /// original's `thread.join()` would — no caller does that.
    pub fn stop(&self) {
        let thread = {
            let mut inner = self.inner.lock().unwrap();
            if !inner.has_service {
                return;
            }
            inner.stopped = true;
            // `service->stop()`: handlers still queued are destroyed
            // unrun, the running one finishes.
            if let Some(stop_requested) = inner.stop_requested.take() {
                stop_requested.store(true, Ordering::SeqCst);
            }
            inner.queue = None;
            inner.joining = true;
            inner.thread.take()
        };
        if let Some(thread) = thread {
            let _ = thread.join();
        }
        let mut inner = self.inner.lock().unwrap();
        inner.joining = false;
        inner.has_service = false;
    }

    /// Post a handler to the service (`get_service()` + async op).
    /// Returns whether it was queued; a queued handler runs on the
    /// worker unless `stop()` or a panicking handler gets there
    /// first. Without a running service it never runs.
    pub fn post(&self, handler: impl FnOnce() + Send + 'static) -> bool {
        let inner = self.inner.lock().unwrap();
        match &inner.queue {
            Some(queue) => queue.send(Box::new(handler)).is_ok(),
            None => false,
        }
    }

    /// Whether the service exists (started and not yet stopped
    /// through to deletion).
    pub fn has_service(&self) -> bool {
        self.inner.lock().unwrap().has_service
    }

    /// The `stopped` flag: set by `stop()` before the join, cleared
    /// by the next fresh `start()`.
    pub fn is_stopped(&self) -> bool {
        self.inner.lock().unwrap().stopped
    }
}

impl Drop for NetworkConnection {
    /// `~NetworkConnection() { stop(); }` — unreachable for the
    /// singleton, real for an isolated service.
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    fn wait_until(mut condition: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !condition() {
            assert!(Instant::now() < deadline, "condition not met in time");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn start_post_stop_restart_lifecycle() {
        let connection = NetworkConnection::new();
        assert!(!connection.has_service());
        assert!(!connection.post(|| panic!("must not run")));
        connection.stop(); // no service: no-op

        assert!(connection.start());
        assert!(connection.start(), "already running answers true");
        assert!(connection.has_service());
        assert!(!connection.is_stopped());

        // Handlers run in post order, on the worker thread.
        let (sender, receiver) = channel();
        let main_thread = std::thread::current().id();
        for value in [1, 2, 3] {
            let sender = sender.clone();
            assert!(connection.post(move || {
                sender
                    .send((value, std::thread::current().id()))
                    .expect("report");
            }));
        }
        for value in [1, 2, 3] {
            let (got, thread) = receiver.recv().expect("handler ran");
            assert_eq!(got, value);
            assert_ne!(thread, main_thread);
        }

        connection.stop();
        assert!(!connection.has_service());
        assert!(connection.is_stopped());
        assert!(!connection.post(|| panic!("must not run")));
        connection.stop(); // second stop is a no-op

        // After a full stop a fresh service starts (the joined thread
        // is no longer joinable in the original either).
        assert!(connection.start());
        assert!(!connection.is_stopped());
        let ran = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&ran);
        assert!(connection.post(move || flag.store(true, Ordering::SeqCst)));
        wait_until(|| ran.load(Ordering::SeqCst));
        connection.stop();
    }

    #[test]
    fn start_during_stop_answers_false() {
        // The "previous connection has not been terminated yet" path:
        // stop() has set stopped and is joining a busy worker.
        let connection = Arc::new(NetworkConnection::new());
        assert!(connection.start());
        let (started_sender, started_receiver) = channel();
        let (release_sender, release_receiver) = channel::<()>();
        assert!(connection.post(move || {
            started_sender.send(()).expect("started");
            let _ = release_receiver.recv();
        }));
        started_receiver.recv().expect("handler running");

        let stopping = Arc::clone(&connection);
        let stopper = std::thread::spawn(move || stopping.stop());
        wait_until(|| connection.is_stopped());
        assert!(!connection.start(), "joinable + stopped answers false");
        assert!(connection.has_service(), "service deleted only after join");

        release_sender.send(()).expect("release handler");
        stopper.join().expect("stopper");
        assert!(!connection.has_service());
        assert!(connection.start(), "fresh start after the join");
        connection.stop();
    }

    #[test]
    fn queued_handlers_never_run_after_stop() {
        let connection = NetworkConnection::new();
        assert!(connection.start());
        let (started_sender, started_receiver) = channel();
        let (release_sender, release_receiver) = channel::<()>();
        assert!(connection.post(move || {
            started_sender.send(()).expect("started");
            let _ = release_receiver.recv();
        }));
        started_receiver.recv().expect("handler running");
        let ran = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&ran);
        assert!(connection.post(move || flag.store(true, Ordering::SeqCst)));

        // Release the running handler from another thread once stop
        // has begun, so the queued one is still queued at the stop.
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            let _ = release_sender.send(());
        });
        connection.stop();
        assert!(
            !ran.load(Ordering::SeqCst),
            "queued handler destroyed unrun"
        );
    }

    #[test]
    fn panicking_handler_kills_worker_but_start_still_answers_true() {
        let connection = NetworkConnection::new();
        assert!(connection.start());
        let (sender, receiver) = channel();
        assert!(connection.post(move || {
            let _ = sender.send(());
            panic!("handler boom");
        }));
        receiver.recv().expect("handler ran");
        // The worker is dead: posts fail, yet start() answers true
        // (joinable + not stopped) until stop() joins and deletes.
        wait_until(|| !connection.post(|| {}));
        assert!(connection.start());
        assert!(!connection.is_stopped());
        connection.stop();
        assert!(connection.start(), "fresh service after stop");
        let ran = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&ran);
        assert!(connection.post(move || flag.store(true, Ordering::SeqCst)));
        wait_until(|| ran.load(Ordering::SeqCst));
        connection.stop();
    }

    #[test]
    fn instance_is_one_singleton() {
        assert!(std::ptr::eq(
            NetworkConnection::instance(),
            NetworkConnection::instance()
        ));
    }
}

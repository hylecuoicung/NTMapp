//! One native preview at a time. The canvas submits the current request again after an old
//! job finishes, so slider drags cannot queue copies of every intermediate document. While a
//! slider moves, the running preview finishes, so the canvas keeps updating during the drag;
//! once the dialog's values have settled, a preview still running for older ones is cancelled
//! ([`Worker::supersede`]) so a slow one (Gaussian Blur at 1000 px) doesn't hold up the last.

use std::sync::mpsc::{Receiver, Sender, SyncSender, TryRecvError};

use photocraft_engine::jobs::JobCtx;

use crate::filter_dialog::FilterPreviewKey;

pub(crate) struct Computed {
    pub result: Option<(std::sync::Arc<photocraft_doc::Document>, photocraft_compose::Buffer)>,
    pub ms: f64,
}

/// How long the dialog's values must stay unchanged before a stale preview is cancelled. Shorter
/// than a pause in a drag is long; cancelling on every slider step meant no preview finished
/// until the slider stopped.
pub(crate) const SETTLE_MS: f64 = 150.0;

/// The preview being computed: its request, its result channel and its cancellation.
struct Running {
    key: FilterPreviewKey,
    rx: Receiver<Result<Computed, String>>,
    job: JobCtx,
}

type Task = (JobCtx, egui::Context, SyncSender<Result<Computed, String>>, Box<dyn FnOnce(&JobCtx) -> Computed + Send + 'static>);

// NTMapp: from upstream #22278.
/// The previews' own rayon pool, one thread short of the machine. A filter running on the global pool kept every
/// thread busy, so the UI thread's own parallel work (the dialog pane's display conversion) waited behind it on each
/// frame and pins and sliders barely moved during a Blur Gallery drag. `None` when the pool can't be built: the
/// preview then runs on the global pool.
fn preview_pool() -> Option<&'static rayon::ThreadPool> {
    static POOL: std::sync::LazyLock<Option<rayon::ThreadPool>> = std::sync::LazyLock::new(|| {
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get().saturating_sub(1).max(1));
        rayon::ThreadPoolBuilder::new().num_threads(threads).thread_name(|i| format!("filter-preview-{i}")).build().ok()
    });
    POOL.as_ref()
}

#[derive(Default)]
pub(crate) struct Worker {
    running: Option<Running>,
    /// Persistent background worker channel: reused across slider drags to avoid Windows
    /// `CreateThread` overhead on every filter step.
    thread_tx: Option<Sender<Task>>,
    /// The dialog's latest request and when it was first seen (ms).
    latest: Option<(FilterPreviewKey, f64)>,
}

impl Worker {
    pub fn busy(&self) -> bool {
        self.running.is_some()
    }

    fn ensure_thread(&mut self) -> Result<&Sender<Task>, String> {
        if self.thread_tx.is_none() {
            let (task_tx, task_rx) = std::sync::mpsc::channel::<Task>();
            std::thread::Builder::new()
                .name("filter-preview".into())
                .spawn(move || {
                    while let Ok((work, ctx, tx, compute)) = task_rx.recv() {
                        let run = || match preview_pool() {
                            Some(pool) => pool.install(|| compute(&work)),
                            None => compute(&work),
                        };
                        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)).map_err(|_| "Filter preview failed".to_string());
                        let _ = tx.send(result);
                        ctx.request_repaint();
                    }
                })
                .map_err(|e| format!("Could not start filter preview: {e}"))?;
            self.thread_tx = Some(task_tx);
        }
        self.thread_tx.as_ref().ok_or_else(|| "Filter preview worker unavailable".to_string())
    }

    /// Never wait for a previous computation and never spawn a second concurrent preview.
    /// `compute` gets the preview's cancellation context ([`Worker::supersede`]).
    pub fn start(&mut self, key: FilterPreviewKey, ctx: egui::Context, compute: impl FnOnce(&JobCtx) -> Computed + Send + 'static) -> Result<bool, String> {
        if self.busy() {
            return Ok(false);
        }
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let job = JobCtx::new();
        let task: Task = (job.clone(), ctx, tx, Box::new(compute));
        if let Err(std::sync::mpsc::SendError(task)) = self.ensure_thread()?.send(task) {
            // Worker exited unexpectedly: respawn once and retry.
            self.thread_tx = None;
            self.ensure_thread()?.send(task).map_err(|_| "Filter preview worker disconnected".to_string())?;
        }
        self.running = Some(Running { key, rx, job });
        Ok(true)
    }

    /// The dialog wants `latest` at time `now_ms`. Once that request has been unchanged for
    /// [`SETTLE_MS`], a running preview for anything else is cancelled, so it stops at its next
    /// check and the latest can start (`poll` discards its result). While the request keeps
    /// changing (a slider drag) the running preview is left to finish and be shown.
    pub fn supersede(&mut self, latest: &FilterPreviewKey, now_ms: f64) {
        let since = match &self.latest {
            Some((key, t)) if key == latest => *t,
            _ => {
                self.latest = Some((latest.clone(), now_ms));
                now_ms
            }
        };
        if now_ms - since < SETTLE_MS {
            return;
        }
        if let Some(r) = &self.running
            && &r.key != latest
        {
            r.job.cancel();
        }
    }

    pub fn poll(&mut self) -> Option<(FilterPreviewKey, Result<Computed, String>)> {
        let result = match self.running.as_ref()?.rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err("Filter preview worker disconnected".to_string()),
        };
        let running = self.running.take()?;
        // NTMapp: from upstream commit 84d87e5c13. A cancelled preview's result is discarded: a cancelled run (Preview
        // turned off and on again, a stale value) reports no result, and stored under its key that would stop the
        // same request from computing again.
        if running.job.cancelled() {
            return None;
        }
        Some((running.key, result))
    }
}

/// Stop and release previews of closed dialogs even when their canvas is no longer being drawn.
pub(crate) fn discard_closed(app: &mut crate::PhotocraftApp) {
    use craft::ui::dialog::StackDialog as _;
    use craft::ui::patterns::form_dialogs::HostedParamDialog;
    // An open parameter dialog with its Preview box on keeps the preview alive; a smart filter edit also needs
    // its target, read from the value the open captured.
    let visible = app.framework.dialogs.stack().ids().any(|id| {
        let Some(dialog) = app.framework.dialogs.get_by_id::<HostedParamDialog>(id) else { return false };
        let Some(key) = dialog.key() else { return false };
        let captured = crate::dialogs::params::captured(app, key);
        dialog.is_previewing() && (!crate::smart_filter_dialog::is_target(&captured) || crate::smart_filter_dialog::validate_target(app, &captured).is_ok())
    });
    if !visible {
        if let Some(r) = &app.filter_preview_worker.running {
            r.job.cancel();
        }
        let _ = app.filter_preview_worker.poll();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn key(dialog: u64, revision: u64, colors: u32) -> FilterPreviewKey {
        FilterPreviewKey {
            doc: photocraft_doc::DocId(1),
            revision,
            sources: Vec::new(),
            dialog: craft::ui::dialog::DialogId::unique(dialog),
            open: 0,
            active: None,
            target: Default::default(),
            command: "image.mode.indexedColor".into(),
            params: json!({"colors": colors}),
            k: 1,
            tool_colors: ([0.0, 0.0, 0.0, 1.0], [1.0; 4]),
            scratch: 0,
        }
    }

    fn finish(worker: &mut Worker) -> (FilterPreviewKey, Result<Computed, String>) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            if let Some(result) = worker.poll() {
                return result;
            }
            assert!(std::time::Instant::now() < deadline, "preview worker did not finish");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    #[test]
    fn blocked_preview_does_not_block_ui_or_queue_slider_requests() {
        let mut worker = Worker::default();
        let ctx = egui::Context::default();
        let (release, wait) = std::sync::mpsc::channel();
        assert!(
            worker
                .start(key(1, 0, 8), ctx.clone(), move |_| {
                    wait.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
                    Computed { result: None, ms: 0.0 }
                })
                .unwrap()
        );
        for colors in [16, 32, 64, 128, 256] {
            ctx.run_ui(Default::default(), |ui| {
                ui.label("The UI still draws");
            })
            .textures_delta
            .clear();
            assert!(worker.poll().is_none());
            assert!(!worker.start(key(1, 0, colors), ctx.clone(), |_| panic!("queued an intermediate request")).unwrap());
        }
        release.send(()).unwrap();
        let (old, result) = finish(&mut worker);
        assert!(result.is_ok());
        let latest = key(1, 0, 256);
        assert_ne!(old, latest); // The canvas paints this as the drag's frame; the newest one is computed next.
        assert!(worker.start(latest.clone(), ctx, |_| Computed { result: None, ms: 1.0 }).unwrap());
        assert_eq!(finish(&mut worker).0, latest);
    }

    #[test]
    fn request_identity_covers_dialog_revision_layer_and_params() {
        let original = key(1, 2, 64);
        assert_ne!(original, key(2, 2, 64));
        assert_ne!(original, key(1, 3, 64));
        assert_ne!(original, key(1, 2, 128));
        let mut layer = original.clone();
        layer.active = Some(photocraft_doc::LayerId(4));
        assert_ne!(original, layer);
    }

    #[test]
    fn escaped_panic_is_an_error_and_worker_can_be_reused() {
        let mut worker = Worker::default();
        worker.start(key(1, 0, 64), Default::default(), |_| panic!("synthetic preview failure")).unwrap();
        assert!(finish(&mut worker).1.is_err());
        assert!(!worker.busy());
        worker.start(key(1, 0, 128), Default::default(), |_| Computed { result: None, ms: 0.0 }).unwrap();
        assert!(finish(&mut worker).1.is_ok());
    }

    #[test]
    fn a_stale_preview_is_cancelled_only_once_the_values_settle() {
        // Cancelling on every slider step meant no preview finished until the slider stopped.
        let mut worker = Worker::default();
        let (send_job, job) = std::sync::mpsc::channel();
        let (release, wait) = std::sync::mpsc::channel::<()>();
        worker
            .start(key(1, 0, 8), Default::default(), move |ctx| {
                send_job.send(ctx.clone()).unwrap();
                let _ = wait.recv_timeout(std::time::Duration::from_secs(5));
                Computed { result: None, ms: 0.0 }
            })
            .unwrap();
        let job = job.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        // A drag: a new value every frame, never settled; the running preview is left to finish.
        for (i, colors) in [16, 32, 64, 128].into_iter().enumerate() {
            worker.supersede(&key(1, 0, colors), 1000.0 + i as f64 * 16.0);
            assert!(!job.cancelled(), "cancelled mid-drag at {colors}");
        }
        // The same request for less than the settle time: still running.
        worker.supersede(&key(1, 0, 128), 1048.0 + SETTLE_MS - 1.0);
        assert!(!job.cancelled());
        // Settled: the stale preview is cancelled.
        worker.supersede(&key(1, 0, 128), 1048.0 + SETTLE_MS);
        assert!(job.cancelled());
        release.send(()).unwrap();
        // The canvas never shows a cancelled preview: it is discarded.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while worker.busy() {
            assert!(worker.poll().is_none(), "the cancelled stale preview is discarded");
            assert!(std::time::Instant::now() < deadline, "the stale preview did not stop");
            std::thread::yield_now();
        }
        // A running preview for the settled request itself is never cancelled.
        let (send_job, job) = std::sync::mpsc::channel();
        worker
            .start(key(1, 0, 128), Default::default(), move |ctx| {
                send_job.send(ctx.clone()).unwrap();
                Computed { result: None, ms: 0.0 }
            })
            .unwrap();
        let job = job.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        worker.supersede(&key(1, 0, 128), 99_999.0);
        assert!(!job.cancelled());
        let _ = finish(&mut worker);
    }

    /// Preview off while a preview computes cancels it (`discard_closed`); turned on again with the
    /// same values, the canvas asks for the same request. The cancelled run's empty result must not
    /// come back as that request's preview, or nothing computes it again.
    #[test]
    fn a_cancelled_preview_is_discarded_so_the_same_request_runs_again() {
        let mut worker = Worker::default();
        let (send_job, job) = std::sync::mpsc::channel();
        let (release, wait) = std::sync::mpsc::channel::<()>();
        worker
            .start(key(1, 0, 8), Default::default(), move |ctx| {
                send_job.send(ctx.clone()).unwrap();
                let _ = wait.recv_timeout(std::time::Duration::from_secs(5));
                // As the canvas's job does: a cancelled run reports no result.
                Computed { result: None, ms: 0.0 }
            })
            .unwrap();
        let job = job.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        worker.running.as_ref().unwrap().job.cancel();
        assert!(job.cancelled());
        release.send(()).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while worker.busy() {
            assert!(worker.poll().is_none(), "a cancelled preview's result is discarded");
            assert!(std::time::Instant::now() < deadline, "the cancelled preview did not stop");
            std::thread::yield_now();
        }
        assert!(worker.start(key(1, 0, 8), Default::default(), |_| Computed { result: None, ms: 0.0 }).unwrap());
        assert_eq!(finish(&mut worker).0, key(1, 0, 8), "the same request computes again");
    }

    /// NTMapp: a filter keeps every thread of the pool it runs on busy. The window draws with parallel work of its own
    /// (the dialog's small picture), which must not stand behind the preview.
    #[test]
    fn a_running_preview_leaves_the_windows_parallel_work_alone() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let limit = std::time::Duration::from_secs(30);
        let mut worker = Worker::default();
        let released = std::sync::Arc::new(AtomicBool::new(false));
        let hold = released.clone();
        let (busy, threads) = std::sync::mpsc::channel();
        worker
            .start(key(1, 0, 8), Default::default(), move |_| {
                rayon::broadcast(|pool| {
                    let _ = busy.send(pool.num_threads());
                    let deadline = std::time::Instant::now() + limit * 2;
                    while !hold.load(Ordering::Acquire) && std::time::Instant::now() < deadline {
                        std::thread::sleep(std::time::Duration::from_millis(1));
                    }
                });
                Computed { result: None, ms: 0.0 }
            })
            .unwrap();
        // Every thread of the preview's pool is held now.
        let count = threads.recv_timeout(limit).unwrap();
        for _ in 1..count {
            threads.recv_timeout(limit).unwrap();
        }
        let (drawn, window) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            rayon::join(|| (), || ());
            let _ = drawn.send(());
        });
        let waited = window.recv_timeout(limit);
        released.store(true, Ordering::Release);
        assert!(waited.is_ok(), "the window's work waited for the preview to end");
        assert!(finish(&mut worker).1.is_ok());
    }
}

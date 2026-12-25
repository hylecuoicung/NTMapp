//! NTMapp: holding a Windows shutdown, restart or sign-out back while work is unsaved (`Services::session_end`).
//!
//! Windows sends `WM_QUERYENDSESSION` to every top-level window and ends the session unless one answers no. winit
//! leaves the answer to Windows, which is yes, and the app never hears of it. The messages of the main window belong
//! to the app-drawn title bar (craft-window's subclass, one per window), so the no comes from the other top-level
//! window on the same thread, the one winit's event loop keeps for itself. The reason for it is registered on both:
//! Windows shows it on the screen that lists what holds the shutdown back, where the user can still shut down anyway.

pub use platform::service;

#[cfg(target_os = "windows")]
mod platform {
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicBool, Ordering};

    use eframe::wgpu::rwh::{HasWindowHandle, RawWindowHandle};
    use photocraft_ui_egui::SessionEndFn;
    use winsafe::{HWND, co};

    /// The class of the window winit's event loop keeps for itself on the main thread.
    const EVENT_LOOP_WINDOW: &str = "Winit Thread Event Target";

    /// Work is unsaved or being saved: the session must not end yet.
    static HOLD: AtomicBool = AtomicBool::new(false);
    /// Windows asked, and the app has not heard of it yet.
    static ASKED: AtomicBool = AtomicBool::new(false);
    /// Wakes the app, which may be idle or minimized when Windows asks.
    static WAKE: OnceLock<egui::Context> = OnceLock::new();

    pub fn service(cc: &eframe::CreationContext<'_>) -> Option<SessionEndFn> {
        let RawWindowHandle::Win32(handle) = cc.window_handle().ok()?.as_raw() else { return None };
        let main = craft_win32::handle(handle.hwnd.get());
        let Some(event_loop) = event_loop_window().filter(|window| craft_win32::try_subclass(craft_win32::raw(window), answer)) else {
            log::warn!("a shutdown will not ask about unsaved work: the event loop's window was not found");
            return None;
        };
        let _ = WAKE.set(cc.egui_ctx.clone());
        let mut shown: Option<String> = None;
        Some(Box::new(move |reason| {
            HOLD.store(reason.is_some(), Ordering::Relaxed);
            if reason != shown.as_deref() {
                for window in [&main, &event_loop] {
                    let _ = match reason {
                        Some(reason) => window.ShutdownBlockReasonCreate(reason),
                        None => window.ShutdownBlockReasonDestroy(),
                    };
                }
                shown = reason.map(str::to_owned);
            }
            ASKED.swap(false, Ordering::Relaxed)
        }))
    }

    /// Answers no to the end of the session while [`HOLD`] says so, and wakes the app to ask the user.
    fn answer(_window: &HWND, message: co::WM, _wparam: usize, _lparam: isize) -> Option<isize> {
        if message != co::WM::QUERYENDSESSION || !HOLD.load(Ordering::Relaxed) {
            return None;
        }
        ASKED.store(true, Ordering::Relaxed);
        if let Some(ctx) = WAKE.get() {
            ctx.request_repaint();
        }
        Some(0)
    }

    fn event_loop_window() -> Option<HWND> {
        let mut found = None;
        let _ = winsafe::EnumThreadWindows(winsafe::GetCurrentThreadId(), |window| {
            if window.GetClassName().is_ok_and(|class| class == EVENT_LOOP_WINDOW) {
                found = Some(window);
            }
            found.is_none()
        });
        found
    }
}

#[cfg(not(target_os = "windows"))]
mod platform {
    use photocraft_ui_egui::SessionEndFn;

    pub fn service(_cc: &eframe::CreationContext<'_>) -> Option<SessionEndFn> {
        None
    }
}

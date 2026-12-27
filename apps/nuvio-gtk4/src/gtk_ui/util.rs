//! Runs blocking work (network, store, catalog) off the GTK thread and hands the result back on it.

use gtk4::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

thread_local! {
    /// Whether the app window was maximized before entering true fullscreen.
    static PRE_FULLSCREEN_MAXIMIZED: Cell<bool> = const { Cell::new(false) };
}

/// Enters true fullscreen, remembering whether the window was maximized beforehand.
pub fn enter_fullscreen(window: &gtk4::Window) {
    if window.is_fullscreen() {
        return;
    }
    PRE_FULLSCREEN_MAXIMIZED.with(|state| state.set(window.is_maximized()));
    window.fullscreen();
}

/// Leaves true fullscreen. On Windows GTK restores the old windowed geometry (the default
/// 1400×860 size) instead of the maximized state the app opened with, so when the window was
/// maximized before fullscreen we re-maximize it once the transition has completed.
pub fn leave_fullscreen(window: &gtk4::Window) {
    if !window.is_fullscreen() {
        return;
    }
    let was_maximized = PRE_FULLSCREEN_MAXIMIZED.with(|state| state.replace(false));
    window.unfullscreen();
    if !was_maximized {
        return;
    }
    if window.is_fullscreen() {
        // GDK on Windows acknowledges unfullscreen asynchronously: wait for the state change
        // instead of calling maximize() while the surface is still fullscreen.
        let handler: Rc<RefCell<Option<glib::SignalHandlerId>>> = Rc::new(RefCell::new(None));
        let handler_in = handler.clone();
        let id = window.connect_fullscreened_notify(move |window| {
            if window.is_fullscreen() {
                return;
            }
            if let Some(id) = handler_in.borrow_mut().take() {
                window.disconnect(id);
            }
            maximize_next_idle(window.clone());
        });
        *handler.borrow_mut() = Some(id);
    } else {
        maximize_next_idle(window.clone());
    }
}

/// Toggles true fullscreen while preserving the pre-fullscreen maximized state.
pub fn toggle_fullscreen(window: &gtk4::Window) {
    if window.is_fullscreen() {
        leave_fullscreen(window);
    } else {
        enter_fullscreen(window);
    }
}

fn maximize_next_idle(window: gtk4::Window) {
    let immediate = window.clone();
    glib::idle_add_local_once(move || {
        if !immediate.is_fullscreen() {
            immediate.maximize();
        }
    });
    // Windows may still be finishing the unfullscreen SetWindowPos; retry once shortly after if
    // the window ended up windowed at its default size instead of maximized.
    glib::timeout_add_local_once(Duration::from_millis(150), move || {
        if !window.is_fullscreen() && !window.is_maximized() {
            window.maximize();
        }
    });
}

/// Spawns `work` on a worker thread and calls `done` on the GTK main loop with its result.
///
/// The result is delivered through a oneshot future polled by the main context, so the GTK
/// thread sleeps until the worker wakes it instead of polling on a 40 ms timer.
pub fn run_blocking<T, F, D>(name: &'static str, work: F, done: D)
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
    D: FnOnce(T) + 'static,
{
    let (tx, rx) = tokio::sync::oneshot::channel::<T>();
    let spawned = std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            let _ = tx.send(work());
        });
    if spawned.is_err() {
        eprintln!("[gtk4] cannot spawn {name}");
        return;
    }
    glib::spawn_future_local(async move {
        match rx.await {
            Ok(value) => done(value),
            Err(_) => eprintln!("[gtk4] worker {name} ended without a result"),
        }
    });
}

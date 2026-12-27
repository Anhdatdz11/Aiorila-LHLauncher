//! The launcher window: how it is created, what it costs while nobody looks at it, and how it is
//! released completely while the game runs in memory-saving mode.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{
    AppHandle, Manager, PhysicalPosition, PhysicalSize, WebviewWindow, WebviewWindowBuilder,
};

use crate::error::LauncherError;
use crate::orchestrator::LauncherRuntime;
use crate::settings::UiLanguage;

pub const MAIN: &str = "main";
const TRAY: &str = "main-tray";

/// The graphics driver inside the GPU process is most of the launcher's memory. Drawing without it
/// is only cheap enough because memory-saving mode has no endless animation. The first two are what
/// wry passes by default, which own arguments replace.
const LIGHT_BROWSER_ARGS: &str =
    "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --autoplay-policy=no-user-gesture-required --disable-gpu";

const AWAKE: u8 = 0;
const ASLEEP: u8 = 1;
const REOPEN: u8 = 2;

#[derive(Clone, Copy)]
struct Bounds {
    position: PhysicalPosition<i32>,
    size: PhysicalSize<u32>,
}

#[derive(Default)]
pub struct WindowShell {
    wanted: AtomicU8,
    /// One change at a time: a window must be gone before its label can be used again.
    changing: Mutex<()>,
    /// No window exists on purpose, so losing the last one does not end the program.
    without_window: AtomicBool,
    minimized: AtomicBool,
    /// "Quit" was chosen without a window; the next one opens with the question.
    ask_close: AtomicBool,
    bounds: Mutex<Option<Bounds>>,
}

impl WindowShell {
    /// Nobody can see the window, so sending it every log line would be wasted work.
    pub fn is_hidden(&self) -> bool {
        self.minimized.load(Ordering::Relaxed) || self.without_window.load(Ordering::Relaxed)
    }

    pub fn take_close_question(&self) -> bool {
        self.ask_close.swap(false, Ordering::SeqCst)
    }

    pub fn keeps_running_without_window(&self) -> bool {
        self.without_window.load(Ordering::SeqCst)
    }
}

/// Creates the window from `tauri.conf.json` with everything set that has to be known up front.
pub fn open_main(app: &AppHandle, light: bool) -> Result<WebviewWindow, LauncherError> {
    let failed = |e: tauri::Error| LauncherError::ProcessFailed(format!("launcher window: {e}"));
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|w| w.label == MAIN)
        .ok_or_else(|| LauncherError::ProcessFailed("launcher window is not configured".into()))?;
    let bounds = *app
        .state::<WindowShell>()
        .bounds
        .lock()
        .unwrap_or_else(|e| e.into_inner());

    let mut builder = WebviewWindowBuilder::from_config(app, config)
        .map_err(failed)?
        // The own Paste entry would otherwise raise a browser permission prompt.
        .enable_clipboard_access()
        .visible(bounds.is_none());
    // One data folder cannot serve two sets of browser arguments at the same time: the second window
    // fails to open. So normal mode sets none, to match launchers up to 1.1.0 that may still be open
    // or closing during an update, and memory-saving mode has its own folder.
    if light {
        builder = builder.additional_browser_args(LIGHT_BROWSER_ARGS);
        if let Ok(dir) = app.path().app_local_data_dir() {
            builder = builder.data_directory(dir.join("light"));
        }
    }
    let window = builder.build().map_err(failed)?;
    remove_browser_parts(&window);
    if let Some(bounds) = bounds {
        let _ = window.set_size(bounds.size);
        let _ = window.set_position(bounds.position);
        let _ = window.show();
        let _ = window.set_focus();
    }
    Ok(window)
}

/// Right-click menu of the browser. Its shortcuts are turned off in `tauri.conf.json`.
fn remove_browser_parts(window: &WebviewWindow) {
    #[cfg(windows)]
    if !cfg!(debug_assertions) {
        let _ = window.with_webview(|webview| unsafe {
            if let Ok(settings) = webview
                .controller()
                .CoreWebView2()
                .and_then(|core| core.Settings())
            {
                let _ = settings.SetAreDefaultContextMenusEnabled(false);
            }
        });
    }
    #[cfg(not(windows))]
    let _ = window;
}

/// A minimised window keeps drawing unless the webview is told that it cannot be seen.
fn set_webview_seen(window: &WebviewWindow, seen: bool) {
    #[cfg(windows)]
    let _ = window.with_webview(move |webview| unsafe {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
        };
        use windows_core::Interface;

        let controller = webview.controller();
        let _ = controller.SetIsVisible(seen);
        // Older WebView2 versions do not have this; they only stop drawing.
        if let Ok(core) = controller
            .CoreWebView2()
            .and_then(|core| core.cast::<ICoreWebView2_19>())
        {
            let _ = core.SetMemoryUsageTargetLevel(if seen {
                COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
            } else {
                COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
            });
        }
    });
    #[cfg(not(windows))]
    let _ = (window, seen);
}

/// Called for every move, resize and focus change of the main window.
pub fn on_window_changed(app: &AppHandle) {
    let Some(window) = app.get_webview_window(MAIN) else {
        return;
    };
    let shell = app.state::<WindowShell>();
    let minimized = window.is_minimized().unwrap_or(false);
    if !minimized {
        if let (Ok(position), Ok(size)) = (window.outer_position(), window.inner_size()) {
            *shell.bounds.lock().unwrap_or_else(|e| e.into_inner()) =
                Some(Bounds { position, size });
        }
    }
    if shell.minimized.swap(minimized, Ordering::SeqCst) == minimized {
        return;
    }
    set_webview_seen(&window, !minimized);
    if minimized {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let runtime = app.state::<LauncherRuntime>().inner().clone();
            let light = runtime.config.lock().await.low_memory_mode;
            if light && runtime.game_playing().await {
                sleep(&app);
            }
        });
    }
}

/// Releases the window and its browser processes. A tray icon brings it back.
pub fn sleep(app: &AppHandle) {
    change(app, ASLEEP);
}

/// Shows the window, creating it again if it was released.
pub fn wake(app: &AppHandle) {
    change(app, AWAKE);
}

/// Creates the window again so that a changed memory-saving mode takes full effect.
pub fn reopen(app: &AppHandle) {
    change(app, REOPEN);
}

fn change(app: &AppHandle, wanted: u8) {
    // Another launcher can ask for the window before this one has finished starting.
    if app.try_state::<LauncherRuntime>().is_none() {
        return;
    }
    app.state::<WindowShell>()
        .wanted
        .store(wanted, Ordering::SeqCst);
    let app = app.clone();
    // Creating a window waits for the event loop, so it must not happen on that thread.
    tauri::async_runtime::spawn(async move {
        let runtime = app.state::<LauncherRuntime>().inner().clone();
        let (light, language) = {
            let config = runtime.config.lock().await;
            (config.low_memory_mode, config.language)
        };
        let _ = tauri::async_runtime::spawn_blocking(move || apply(&app, light, language)).await;
    });
}

fn apply(app: &AppHandle, light: bool, language: UiLanguage) {
    let shell = app.state::<WindowShell>();
    let _one = shell.changing.lock().unwrap_or_else(|e| e.into_inner());
    // Only the latest wish counts; a reopen is done once.
    let wanted = shell.wanted.load(Ordering::SeqCst);
    if wanted == REOPEN {
        shell.wanted.store(AWAKE, Ordering::SeqCst);
    }
    let window = app.get_webview_window(MAIN);

    if wanted == ASLEEP {
        let Some(window) = window else { return };
        if add_tray(app, language).is_err() {
            // Without a tray icon there would be no way back.
            let _ = window.minimize();
            return;
        }
        shell.without_window.store(true, Ordering::SeqCst);
        if !close_window(app, &window) {
            shell.without_window.store(false, Ordering::SeqCst);
            app.remove_tray_by_id(TRAY);
        }
        return;
    }

    if let Some(window) = window {
        if wanted != REOPEN {
            let _ = window.unminimize();
            let _ = window.show();
            let _ = window.set_focus();
            return;
        }
        shell.without_window.store(true, Ordering::SeqCst);
        if !close_window(app, &window) {
            shell.without_window.store(false, Ordering::SeqCst);
            return;
        }
    }
    shell.minimized.store(false, Ordering::SeqCst);
    match open_main(app, light).or_else(|_| open_main(app, false)) {
        Ok(_) => {
            shell.without_window.store(false, Ordering::SeqCst);
            app.remove_tray_by_id(TRAY);
        }
        // Still reachable: the tray icon stays and can be clicked again.
        Err(_) => {
            let _ = add_tray(app, language);
        }
    }
}

/// Destroys the window and waits until its label is free again.
fn close_window(app: &AppHandle, window: &WebviewWindow) -> bool {
    if window.destroy().is_err() {
        return false;
    }
    let started = Instant::now();
    while app.get_webview_window(MAIN).is_some() {
        if started.elapsed() > Duration::from_secs(5) {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    true
}

fn add_tray(app: &AppHandle, language: UiLanguage) -> tauri::Result<()> {
    if app.tray_by_id(TRAY).is_some() {
        return Ok(());
    }
    let (open, quit) = match language {
        UiLanguage::Vi => ("Mở Launcher", "Dừng game và thoát"),
        UiLanguage::En => ("Open Launcher", "Stop the game and quit"),
    };
    let menu = Menu::with_items(
        app,
        &[
            &MenuItem::with_id(app, "open", open, true, None::<&str>)?,
            &MenuItem::with_id(app, "quit", quit, true, None::<&str>)?,
        ],
    )?;
    let mut tray = TrayIconBuilder::with_id(TRAY)
        .tooltip("Aiorila-LHLauncher")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => wake(app),
            // Closing asks first while a game runs, so show the window with that question.
            "quit" => {
                app.state::<WindowShell>()
                    .ask_close
                    .store(true, Ordering::SeqCst);
                wake(app);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                wake(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

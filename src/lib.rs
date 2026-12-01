// SPDX-FileCopyrightText: 2026 Sash contributors
// SPDX-License-Identifier: MIT

//! sash — a Quake-style drop-down terminal built on Rune and libghostty-vt.

pub mod app;
pub mod cell_glyphs;
pub mod config;
pub mod ffi;
pub mod integration;
pub mod ipc;
pub mod platform;
pub mod selection;
pub mod split;
pub mod term;
pub mod textops;
pub mod tray;

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use rune::{
    App, AppHandle, AppSpec, Cx, El, KeyEvent, MacWindowOptions, Tx, WindowHandle, WindowOptions,
};

use app::Sash;
use config::Config;
use platform::Screen;

/// Version identity, baked at build time for Settings and bug reports.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const GIT_SHA: &str = env!("SASH_GIT_SHA");
pub const BUILD_DATE: &str = env!("SASH_BUILD_DATE");

/// One line a tester can quote: `0.1.0 (b0b93e3, 2026-11-25)`.
pub fn version_label() -> String {
    format!("{VERSION} ({GIT_SHA}, {BUILD_DATE})")
}

struct Boot {
    cfg: Config,
    screen: Screen,
    width: f32,
    height: f32,
}

static BOOT: OnceLock<Boot> = OnceLock::new();
static HANDLE: OnceLock<AppHandle<Sash>> = OnceLock::new();
/// The main window's native handle, kept for settings that change it while it runs.
static WINDOW: OnceLock<WindowHandle> = OnceLock::new();
/// Whether the visual bell was ringing on the last poll, so the frame that sees it
/// expire still reports a change and clears the ringing tab fill.
static BELL_RINGING: AtomicBool = AtomicBool::new(false);
/// Whether blinking text was in its visible phase on the last poll, so a frame
/// is painted on the poll where the phase flips and not on every wake.
static BLINK_ON: AtomicBool = AtomicBool::new(false);

/// The live panel, if its native window has been created.
pub fn window() -> Option<&'static WindowHandle> {
    WINDOW.get()
}

/// The running app, for work that arrives off the UI thread.
pub fn handle() -> Option<&'static AppHandle<Sash>> {
    HANDLE.get()
}

fn init() -> Sash {
    // `run` sets `BOOT` before `App::new` and `HANDLE` before `app.run()`, so
    // the first view always sees both; a miss means the boot order broke, not
    // that the file is bad.
    let boot = BOOT.get().expect("boot");
    Sash::new(
        boot.cfg.clone(),
        boot.screen,
        HANDLE.get().expect("handle").clone(),
        boot.width,
        boot.height,
    )
}

fn view(s: &Sash, cx: &mut Cx<Sash>) -> El {
    app::view(s, cx)
}

/// Report a change on the poll where the visual bell starts or stops.
///
/// The bell fill is driven by the clock rather than terminal state, so without
/// this the poll that sees the bell expire would return false and Rune would keep
/// the last painted frame lit.
fn bell_toggled(ringing: bool, last: &AtomicBool) -> bool {
    last.swap(ringing, Ordering::Relaxed) != ringing
}

/// Report a change on the poll where blinking text enters or leaves its visible
/// phase, so the glyphs are painted or cleared instead of holding the last frame.
fn blink_toggled(on: bool, last: &AtomicBool) -> bool {
    last.swap(on, Ordering::Relaxed) != on
}

fn poll(s: &mut Sash, seconds: f64, tx: &mut Tx) -> bool {
    s.now = seconds;
    let mut changed = false;
    if s.want_show {
        s.want_show = false;
        s.show();
        changed = true;
    }
    // The window opens at zero height, so a display change is placed and resized
    // before the reveal starts instead of flashing the old surface mid-slide.
    if platform::take_display_change() {
        // A display came or went: resolve the configured target again, so the panel
        // follows a display back into the arrangement as soon as it is plugged in.
        s.want_place = true;
    }
    changed |= s.sync_display(tx);
    changed |= s.tick_animation();
    if !s.refined {
        s.refined = true;
        changed |= s.init_metrics();
    }
    changed |= s.ensure_hotkey();
    changed |= s.sync_shell_edit();
    changed |= s.sync_font_edit();
    changed |= s.pump();
    // A tab switched from the keyboard or a menu brings its chip into the strip.
    s.reveal_active(tx);
    // A visual bell is a short colour flash, so keep frames coming until it fades;
    // the frame that sees it stop must repaint to clear the fill.
    let ringing = s.tabs.iter().any(|tab| tab.bell_until() > s.now);
    if ringing {
        tx.wake_after(std::time::Duration::from_millis(100));
    }
    changed |= bell_toggled(ringing, &BELL_RINGING);
    // Blinking text is clock-driven too: wake while any visible cell blinks, and
    // repaint on the poll that flips the phase. Nothing blinking means no wakes.
    let blinking = s.has_blink();
    if blinking {
        tx.wake_after(std::time::Duration::from_millis(100));
    }
    changed |= blink_toggled(blinking && s.blink_on(), &BLINK_ON);
    changed |= s.sync_find();
    changed |= s.sync_rename();
    // An incremental scrollback search keeps ticking until it has caught up.
    if s.find.open && !s.find.complete && !s.find.needle.is_empty() {
        tx.wake_after(std::time::Duration::ZERO);
    }
    // A slide stepped from the frame clock has to ask for the next frame itself:
    // otherwise the window goes to rest after the frame that started it and the
    // reveal freezes partway down (and the hide never reaches `handle.hide`).
    if s.anim.is_some() {
        tx.wake_after(std::time::Duration::ZERO);
    }
    changed
}

fn setup(s: &mut Sash, waker: rune::Waker) {
    platform::watch_display_changes(waker);
    if let Err(e) = ipc::ensure_token() {
        eprintln!("sash: external commands disabled: {e}");
    }
    ipc::listen();
    if s.tray.is_none() && std::env::var_os("SASH_NO_TRAY").is_none() {
        tray::forward_events();
        s.tray = tray::build();
        s.apply_menu_bar_click();
        if s.tray.is_some() {
            eprintln!("sash: menu-bar item ready (hotkey {})", s.cfg.hotkey);
        }
    }
}

fn on_key(s: &mut Sash, ev: &KeyEvent, tx: &mut Tx) -> bool {
    s.key(ev, tx);
    true
}

fn on_focus(s: &mut Sash, focused: bool, _tx: &mut Tx) {
    s.focus_changed(focused);
}

fn on_modifiers(s: &mut Sash, mods: rune::Mods, _tx: &mut Tx) {
    s.set_modifiers(mods);
}

fn on_ime(s: &mut Sash, ev: &rune::Ime, _tx: &mut Tx) -> bool {
    s.ime(ev)
}

fn on_quit(s: &mut Sash, _tx: &mut Tx) {
    s.save_session();
    ipc::cleanup();
}

/// A GUI launch has no terminal, so stderr would be lost. Testers can send the
/// platform log with a bug report instead.
#[cfg(unix)]
fn init_log() {
    use std::io::IsTerminal;
    use std::os::fd::AsRawFd;

    if std::io::stderr().is_terminal() {
        return;
    }
    let Some(home) = std::env::var_os("HOME") else {
        return;
    };
    let home = std::path::PathBuf::from(home);
    let dir = if cfg!(target_os = "macos") {
        home.join("Library/Logs/Sash")
    } else {
        std::env::var_os("XDG_STATE_HOME")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| home.join(".local/state"))
            .join("sash")
    };
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let path = dir.join("sash.log");
    // One session's scrollback is not worth growing without bound; start clean.
    if std::fs::metadata(&path).is_ok_and(|meta| meta.len() > 1_000_000) {
        let _ = std::fs::remove_file(&path);
    }
    let Ok(file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    else {
        return;
    };
    // SAFETY: dup2 onto this process's own stderr before the app starts threads.
    unsafe { libc::dup2(file.as_raw_fd(), libc::STDERR_FILENO) };
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        default(info);
        eprintln!(
            "backtrace:
{}",
            std::backtrace::Backtrace::force_capture()
        );
    }));
    eprintln!(
        "--- sash {} on {} {} ---",
        version_label(),
        std::env::consts::OS,
        std::env::consts::ARCH
    );
}

#[cfg(not(unix))]
fn init_log() {
    // A Windows GUI launch has no stderr to redirect; the Windows pass adds a
    // file/debugger sink before the app ships there.
}

pub fn run() {
    // A CLI invocation talks to the instance that is already running and exits.
    // Anything starting with a dash belongs to the app (Rune's snapshot and
    // script tooling); Finder's legacy `-psn_` argument means "launch" too.
    let args: Vec<String> = std::env::args().skip(1).collect();
    if ipc::wants_cli(&args) {
        std::process::exit(ipc::cli(&args));
    }
    // A second GUI launch reveals the running instance instead of starting
    // another one that would compete for the hotkey and the socket.
    if ipc::is_second_launch(&args) && ipc::forward_second_launch() {
        return;
    }
    init_log();
    let cfg = Config::load();
    let screen = platform::preferred_screen(cfg.display).unwrap_or_default();

    let width = cfg
        .width
        .unwrap_or_else(|| screen.width_pt())
        .clamp(320.0, screen.width_pt());
    let height = app::panel_height(cfg.height, screen.panel_max_height_pt(cfg.panel_placement));
    let px_w = (width * screen.scale as f32).round() as u32;
    let px_h = (height * screen.scale as f32).round() as u32;
    let x = ((screen.width_px as f32 - px_w as f32) / 2.0).round() as i32;
    let top = 0;

    let _ = BOOT.set(Boot {
        cfg: cfg.clone(),
        screen,
        width,
        height,
    });
    eprintln!(
        "sash: panel {width}x{height} pt at ({x}, {top}) on a {}x{} pt screen, scale {}",
        screen.width_pt(),
        screen.height_pt(),
        screen.scale
    );

    let spec = AppSpec {
        families: ("Inter", platform::MONO_FAMILY),
        poll: Some(poll),
        on_key: Some(on_key),
        setup: Some(setup),
        ..AppSpec::new("sash", (width, height), init, view)
    };

    let native = MacWindowOptions::default()
        .nonactivating_panel(true)
        .shadow(true)
        .corner_radius(12.0)
        .level(if cfg.always_on_top { 26 } else { 25 });
    let options = WindowOptions {
        visible: false,
        borderless: true,
        transparent: true,
        always_on_top: cfg.always_on_top,
        resizable: false,
        position: Some((x, top)),
        physical_size: Some((px_w, px_h)),
        min_size: Some((0.0, 0.0)),
        ..Default::default()
    }
    .macos(native);

    let app = App::new(spec)
        .accessory()
        .keep_running()
        .configured_options(options)
        .on_focus(on_focus)
        .on_modifiers(on_modifiers)
        .on_ime(on_ime)
        .on_quit(on_quit)
        .on_ready(|w| {
            let _ = WINDOW.set(w.clone());
            // Registration needs the running event loop: the first poll after the window
            // exists grabs the configured chord, and rotates it when settings change it.
            if let Some(handle) = HANDLE.get() {
                handle.wake();
            }
        });

    let _ = HANDLE.set(app.handle());
    app.run();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bell_reports_the_frame_where_it_stops() {
        let last = AtomicBool::new(false);
        assert!(bell_toggled(true, &last), "ringing starts a run of frames");
        assert!(!bell_toggled(true, &last), "a ringing bell is not a change");
        assert!(bell_toggled(false, &last), "the expiry frame must repaint");
        assert!(!bell_toggled(false, &last), "and then the app can rest");
    }
}

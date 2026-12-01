// SPDX-FileCopyrightText: 2026 Sash contributors
// SPDX-License-Identifier: MIT

//! macOS screen geometry and panel placement. AppKit supplies the menu-bar inset,
//! which is part of the panel's height now that it covers the menu bar.

use std::ptr::NonNull;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use block2::RcBlock;
use objc2::ClassType;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol};
use objc2::{class, msg_send};
use objc2_app_kit::{NSApplication, NSEvent, NSPanel, NSScreen};
use objc2_foundation::{MainThreadMarker, NSPoint, NSRect, NSSize, NSString};

use super::{Display, Screen, ordered_displays};
use crate::config::PanelPlacement;

/// The display the pointer is on, with the same geometry `main_screen` reports.
pub fn screen_under_pointer() -> Option<Screen> {
    let mtm = MainThreadMarker::new()?;
    let pointer = NSEvent::mouseLocation();
    let screens = NSScreen::screens(mtm);
    let screen = screens
        .iter()
        .find(|screen| {
            let frame = screen.frame();
            pointer.x >= frame.origin.x
                && pointer.x < frame.origin.x + frame.size.width
                && pointer.y > frame.origin.y
                && pointer.y <= frame.origin.y + frame.size.height
        })
        .or_else(|| NSScreen::mainScreen(mtm))?;
    Some(screen_from(&screen))
}

fn screen_from(screen: &NSScreen) -> Screen {
    let frame = screen.frame();
    let visible = screen.visibleFrame();
    let scale = screen.backingScaleFactor();
    // Cocoa is bottom-left origin; the menu bar is the gap between the top of the
    // frame and the top of the visible frame.
    let top_pt = (frame.origin.y + frame.size.height) - (visible.origin.y + visible.size.height);
    Screen {
        id: screen_number(screen),
        x_pt: frame.origin.x,
        y_pt: frame.origin.y,
        top: (top_pt * scale).round() as i32,
        width_px: (frame.size.width * scale).round() as u32,
        height_px: (frame.size.height * scale).round() as u32,
        usable_height_px: (visible.size.height * scale).round() as u32,
        scale,
    }
}

pub fn main_screen() -> Option<Screen> {
    let mtm = MainThreadMarker::new()?;
    let screen = NSScreen::mainScreen(mtm)?;
    Some(screen_from(&screen))
}

/// Every display, numbered for the settings page and the `display` config.
pub fn displays() -> Vec<Display> {
    let Some(mtm) = MainThreadMarker::new() else {
        return Vec::new();
    };
    let main_id = NSScreen::mainScreen(mtm).map(|screen| screen_number(&screen));
    let screens = NSScreen::screens(mtm)
        .iter()
        .map(|screen| {
            let id = screen_number(&screen);
            (
                screen_from(&screen),
                screen.localizedName().to_string(),
                Some(id) == main_id,
            )
        })
        .collect();
    ordered_displays(screens)
}

static DISPLAYS_CHANGED: AtomicBool = AtomicBool::new(false);
static WATCHING: OnceLock<()> = OnceLock::new();

/// Whether AppKit reported a display being added, removed, or reconfigured since
/// the last poll.
pub fn take_display_change() -> bool {
    DISPLAYS_CHANGED.swap(false, Ordering::AcqRel)
}

/// Wake the app when displays come or go, so a panel pinned to a display can move
/// to it as soon as it is plugged in, or back to the main display when it leaves.
pub fn watch_display_changes(waker: rune::Waker) {
    if MainThreadMarker::new().is_none() || WATCHING.set(()).is_err() {
        return;
    }
    let block = RcBlock::new(move |_note: NonNull<AnyObject>| {
        DISPLAYS_CHANGED.store(true, Ordering::Release);
        waker();
    });
    // SAFETY: `MainThreadMarker` above proves this is the main thread, which is
    // where AppKit's notification centre is used. `center`, `name` and `block`
    // are locals alive across the whole call and are passed as borrowed pointers
    // only; the centre copies the block, so the closure outlives this stack frame
    // and its captured `waker` stays valid. The system retains the returned
    // observer token, and nothing removes the observer, so the watch lasts for
    // the process; forgetting our reference is safe and `WATCHING` keeps this to
    // one registration.
    unsafe {
        let center: Retained<AnyObject> = msg_send![class!(NSNotificationCenter), defaultCenter];
        let name = NSString::from_str("NSApplicationDidChangeScreenParametersNotification");
        let token: Option<Retained<AnyObject>> = msg_send![
            &*center,
            addObserverForName: &*name,
            object: std::ptr::null::<AnyObject>(),
            queue: std::ptr::null::<AnyObject>(),
            usingBlock: &*block
        ];
        std::mem::forget(token);
    }
}

/// The system alert sound, for an audible terminal bell.
pub fn beep() {
    objc2_app_kit::NSBeep();
}

/// Keep the panel above the menu bar (window level 24). Level 25 is AppKit's
/// status-window level; always-on-top goes one higher to cover status items too.
/// Both remain below transient UI such as menus.
pub fn set_panel_level(always_on_top: bool) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    if let Some(panel) = app
        .windows()
        .iter()
        .find(|window| window.isKindOfClass(NSPanel::class()))
    {
        panel.setLevel(if always_on_top { 26 } else { 25 });
    }
}

/// Put the panel's window on the display `id`, centred across it and flush with
/// that display's physical top edge (or its menu bar), in AppKit points. Returns
/// false before the panel's native window exists, so the caller can fall back to
/// Rune's placement.
pub fn place_panel(id: u32, width: f64, height: f64, placement: PanelPlacement) -> bool {
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    let screens = NSScreen::screens(mtm);
    let Some(screen) = screens.iter().find(|screen| screen_number(screen) == id) else {
        return false;
    };
    let frame = screen.frame();
    let visible = screen.visibleFrame();
    let inset = (frame.origin.y + frame.size.height) - (visible.origin.y + visible.size.height);
    let x = frame.origin.x + (frame.size.width - width) / 2.0;
    let top = match placement {
        PanelPlacement::ScreenTop => frame.origin.y + frame.size.height,
        PanelPlacement::BelowMenuBar => frame.origin.y + frame.size.height - inset,
    };
    let y = top - height;
    let rect = NSRect::new(NSPoint::new(x, y), NSSize::new(width, height));
    let app = NSApplication::sharedApplication(mtm);
    let Some(panel) = app
        .windows()
        .iter()
        .find(|window| window.isKindOfClass(NSPanel::class()))
    else {
        return false;
    };
    if panel.frame() != rect {
        panel.setFrame_display(rect, true);
        panel.invalidateShadow();
    }
    true
}

fn screen_number(screen: &NSScreen) -> u32 {
    // SAFETY: the only callers, `screen_from` and `displays`, reach here after
    // `MainThreadMarker::new()` succeeded, so `NSScreen` is queried on the main
    // thread. `deviceDescription` and `objectForKey:` return unretained,
    // autoreleased objects that stay alive for this call because no pool is
    // drained inside it; neither pointer escapes, only the copied scalar.
    unsafe {
        let description: *mut AnyObject = msg_send![screen, deviceDescription];
        let key = NSString::from_str("NSScreenNumber");
        let number: *mut AnyObject = msg_send![description, objectForKey: &*key];
        msg_send![number, unsignedIntValue]
    }
}

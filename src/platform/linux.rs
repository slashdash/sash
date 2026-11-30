// SPDX-FileCopyrightText: 2026 Sash contributors
// SPDX-License-Identifier: MIT

//! Linux screen geometry. X11/XWayland-first: Rune's window is an X11 window, so
//! display positions and sizes come from the X11 desktop. Work-area insets (a
//! GNOME or KDE panel) are resolved in the Linux/X11 pass.

use super::{Display, Screen, ordered_displays};

/// Every display, numbered for the settings page and the `display` config.
pub fn displays() -> Vec<Display> {
    let screens = rune::displays()
        .into_iter()
        .enumerate()
        .map(|(i, display)| {
            let scale = if display.scale > 0.0 {
                display.scale
            } else {
                1.0
            };
            let screen = Screen {
                id: i as u32 + 1,
                x_pt: display.position.0 as f64 / scale,
                y_pt: display.position.1 as f64 / scale,
                top: 0,
                width_px: display.size.0,
                height_px: display.size.1,
                usable_height_px: display.size.1,
                scale,
            };
            (
                screen,
                display.name.unwrap_or_else(|| format!("Display {}", i + 1)),
                display.primary,
            )
        })
        .collect();
    ordered_displays(screens)
}

/// Rune reads the pointer's display internally but does not expose it yet; follow
/// the primary display until the X11 pass can ask the pointer.
pub fn screen_under_pointer() -> Option<Screen> {
    main_screen()
}

pub fn main_screen() -> Option<Screen> {
    displays().first().map(|display| display.screen)
}

pub fn take_display_change() -> bool {
    false
}

pub fn watch_display_changes(_waker: rune::Waker) {}

pub fn beep() {
    // The audible bell is wired with the rest of the Linux desktop integration.
}

pub fn set_panel_level(always_on_top: bool) {
    if let Some(window) = crate::window() {
        window.set_always_on_top(always_on_top);
    }
}

pub fn place_panel(
    id: u32,
    _width: f64,
    _height: f64,
    placement: crate::config::PanelPlacement,
) -> bool {
    let Some(window) = crate::window() else {
        return false;
    };
    let displays = rune::displays();
    let Some(display) = displays.get(id.saturating_sub(1) as usize) else {
        return false;
    };
    let target = display
        .id
        .clone()
        .map_or(rune::DisplayTarget::Primary, rune::DisplayTarget::Id);
    // The work area (a GNOME or KDE panel) is the Linux/X11 pass. Until then a
    // "below" panel starts at the top edge like a covering one.
    let margin = match placement {
        crate::config::PanelPlacement::ScreenTop | crate::config::PanelPlacement::BelowMenuBar => {
            0.0
        }
    };
    window.place(
        target,
        rune::OverlayPlacement::Edge {
            edge: rune::ScreenEdge::Top,
            margin,
            align: rune::Align::Center,
            inset: 0.0,
        },
    );
    true
}

// SPDX-FileCopyrightText: 2026 Sash contributors
// SPDX-License-Identifier: MIT

//! Desktop geometry and panel placement.
//!
//! The shared types live here; each desktop has its own implementation. macOS uses
//! AppKit for the menu-bar inset and the panel's native window level. Linux is
//! X11/XWayland-first: Rune's window is an X11 window, so work areas and placement
//! are X11's. Windows uses Rune's monitor list and work area.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "linux")]
use linux as imp;
#[cfg(target_os = "macos")]
use macos as imp;
#[cfg(target_os = "windows")]
use windows as imp;

use crate::config::PanelPlacement;

pub use imp::{
    beep, displays, place_panel, set_panel_level, take_display_change, watch_display_changes,
};
use imp::{main_screen, screen_under_pointer};

/// The terminal's monospaced family for this desktop. Rune resolves the list;
/// `ui-monospace` stands for the installed system monospace families.
#[cfg(target_os = "linux")]
pub const MONO_FAMILY: &str = "ui-monospace";
#[cfg(target_os = "macos")]
pub const MONO_FAMILY: &str = "Menlo";
#[cfg(target_os = "windows")]
pub const MONO_FAMILY: &str = "Cascadia Mono, Consolas";

#[derive(Clone, Copy, Debug)]
pub struct Screen {
    /// `CGDirectDisplayID` on macOS; a 1-based index elsewhere.
    pub id: u32,
    /// Left edge in the desktop's global point space, for ordering displays.
    pub x_pt: f64,
    /// Bottom edge in Cocoa's global point space on macOS, top edge elsewhere.
    pub y_pt: f64,
    /// Physical pixels from the top of the display to the top of the usable area
    /// (the menu bar on macOS, a top taskbar on Windows), in top-left coordinates.
    pub top: i32,
    pub width_px: u32,
    pub height_px: u32,
    /// Physical pixels between the system bar and the Dock/taskbar (the work area).
    pub usable_height_px: u32,
    pub scale: f64,
}

impl Default for Screen {
    #[cfg(target_os = "macos")]
    fn default() -> Self {
        Self {
            id: 0,
            x_pt: 0.0,
            y_pt: 0.0,
            top: 24,
            width_px: 1440 * 2,
            height_px: 900 * 2,
            usable_height_px: 900 * 2 - 24 - 160,
            scale: 2.0,
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn default() -> Self {
        Self {
            id: 0,
            x_pt: 0.0,
            y_pt: 0.0,
            top: 0,
            width_px: 1920,
            height_px: 1080,
            usable_height_px: 1080,
            scale: 1.0,
        }
    }
}

impl Screen {
    pub fn width_pt(&self) -> f32 {
        (self.width_px as f64 / self.scale) as f32
    }
    pub fn height_pt(&self) -> f32 {
        (self.height_px as f64 / self.scale) as f32
    }
    /// Height in points from the physical top of the display down to the Dock: the
    /// visible frame plus the system-bar strip that the panel covers.
    pub fn usable_height_pt(&self) -> f32 {
        (self.usable_height_px as f64 / self.scale) as f32 + self.inset_pt()
    }
    /// The system bar's height in points, the gap between the screen top and its
    /// usable area.
    pub fn inset_pt(&self) -> f32 {
        (self.top as f64 / self.scale) as f32
    }
    /// The tallest panel this display can hold for a placement: to the Dock when
    /// covering the system bar, or from beneath it to the Dock.
    pub fn panel_max_height_pt(&self, placement: PanelPlacement) -> f32 {
        match placement {
            PanelPlacement::ScreenTop => self.usable_height_pt(),
            PanelPlacement::BelowMenuBar => (self.usable_height_pt() - self.inset_pt()).max(120.0),
        }
    }
}

/// A display in the order the `display` config numbers them: the primary display
/// first, then the rest left to right and top to bottom.
#[derive(Clone, Debug)]
pub struct Display {
    /// 1-based number stored in the config.
    pub index: u32,
    pub name: String,
    pub screen: Screen,
}

/// The screen the panel should use: the configured 1-based display, or the screen
/// under the pointer when following it. A configured display that is not plugged in
/// falls back to the primary display; the caller re-resolves when displays change.
pub fn preferred_screen(display: Option<u32>) -> Option<Screen> {
    let screens = displays();
    match display.filter(|n| *n > 0) {
        Some(n) => screens
            .iter()
            .find(|display| display.index == n)
            .map(|display| display.screen)
            .or_else(main_screen)
            .or_else(|| screens.first().map(|display| display.screen)),
        None => screen_under_pointer()
            .or_else(main_screen)
            .or_else(|| screens.first().map(|display| display.screen)),
    }
}

pub(super) fn ordered_displays(mut screens: Vec<(Screen, String, bool)>) -> Vec<Display> {
    screens.sort_by(|a, b| {
        b.2.cmp(&a.2)
            .then(a.0.x_pt.total_cmp(&b.0.x_pt))
            .then(b.0.y_pt.total_cmp(&a.0.y_pt))
    });
    screens
        .into_iter()
        .enumerate()
        .map(|(i, (screen, name, _))| Display {
            index: i as u32 + 1,
            name,
            screen,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(id: u32, x_pt: f64, y_pt: f64) -> Screen {
        Screen {
            id,
            x_pt,
            y_pt,
            ..Screen::default()
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn panel_height_starts_above_the_menu_bar_and_ends_at_the_dock() {
        let screen = Screen::default();
        assert_eq!(screen.inset_pt(), 12.0);
        assert_eq!(screen.usable_height_pt(), 820.0);
        assert_eq!(screen.height_pt() - screen.usable_height_pt(), 80.0);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn placement_decides_whether_the_panel_covers_the_menu_bar() {
        let screen = Screen::default();
        assert_eq!(screen.panel_max_height_pt(PanelPlacement::ScreenTop), 820.0);
        assert_eq!(
            screen.panel_max_height_pt(PanelPlacement::BelowMenuBar),
            808.0
        );
    }

    #[test]
    fn displays_start_with_the_primary_screen_then_read_left_to_right() {
        let list = ordered_displays(vec![
            (at(3, 1800.0, 0.0), "external".into(), false),
            (at(2, -1200.0, 240.0), "left".into(), false),
            (at(1, 0.0, 0.0), "built-in".into(), true),
        ]);
        let names: Vec<&str> = list.iter().map(|display| display.name.as_str()).collect();
        assert_eq!(names, ["built-in", "left", "external"]);
        assert_eq!(
            list.iter().map(|display| display.index).collect::<Vec<_>>(),
            [1, 2, 3]
        );
    }
}

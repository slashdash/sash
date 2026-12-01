# Changelog

All notable changes to Sash are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.2.0] - 2026-12-02

### Added

- Contributor documentation: `docs/coding-standards.md` records the code,
  security, test and review rules, with an `AGENTS.md` quick reference for
  coding agents and an `.editorconfig`.
- Split panes are resizable by dragging their divider and zoomable with
  `⌘⇧Return`; split trees, ratios and focus are restored across launches.
- A shell that exits closes its pane; the last pane closes the tab and the last
  tab hides the panel.
- Configurable bell: `off`, `visual`, `audible` or `both` (default `visual`).
- `menu_bar_click` setting: left-click toggles the panel (default) or opens the
  existing menu; right-click always opens the menu.
- Shell-integration installer for zsh, bash and fish, which appends guarded
  OSC 133 hooks for prompt jumps, command-finished notices and cwd tracking.
- Command-line client: `sash open`, `run`, `new-tab`, `toggle` and `settings`
  reach the running instance through a token-guarded Unix socket.
- The tab strip scrolls when the tabs outgrow it: a sideways trackpad swipe or
  the wheel over the strip reaches every tab, the edges fade while chips are
  hidden under them, and selecting a tab scrolls it into view.

### Fixed

- Shift+Backslash types a pipe again: the key encoder now reports the Shift the
  layout's text already applied, so fish and other Kitty-protocol readers get
  `|` instead of a CSI-u sequence they drop.
- The cursor repaints after cursor-only moves (Left/Right at a prompt, hide,
  show and style changes), and the visual bell clears when it stops ringing.
- Opening several tabs quickly no longer leaves hollow unread rings on them: a
  shell's own startup banner and prompt only count as unread once the pane has
  actually been used.
- New tabs open in the active tab's directory, or the home directory when there
  is none, instead of `/`; a pane gets a real rect when the panel reopens after
  the last tab closes, and focusing another pane while zoomed no longer leaves a
  zero-size pane.
- Paste and close/quit confirmations block clicks behind them, and unhandled Cmd
  chords no longer reach the pty.
- The font-size control can represent the configured size (6–72 pt), and the
  pane background follows the terminal's default background (OSC 11, reverse
  video).
- A config file that cannot be read is no longer overwritten with defaults, and
  opacity is clamped to the settings range.
- External commands now use a 0600 Unix socket instead of a broadcast
  distributed notification, so the token is never exposed to other local
  processes. The client waits for an acknowledgement, and a second launch hands
  off to the running instance instead of starting another.
- The bash integration reports command end and exit status once per command and
  no longer counts a blank Enter as a command.
- App chords keep working while a dialog or field has the keyboard: `⌘Q`, `⌘W`,
  `⌘T` and the other commands no longer go dead in find, the palette, rename, the
  tab menu or a settings field. `⌘W` closes Settings itself. The welcome card
  forwards only quit, hide, settings and font size, so its first-run tab cannot
  be destroyed by a chord.
- A close, rename or tab-menu prompt now follows the tab it was opened for when
  another tab or pane closes, instead of acting on whatever slid into that
  index; dragging a tab remaps them too.
- Session restore keeps up to 64 tabs and 32 panes instead of silently dropping
  everything past 12 tabs and 8 panes, and logs when a pathological session is
  clipped.
- Option-as-Meta sends the physical key's base character (`ESC b` for Option+B,
  with US-layout Shift forms for Option+Shift) instead of macOS's composed glyph
  (`ESC ∫`); the encoder option was also being set with the wrong value width.
- Italic, underline (including double), strikethrough, overline and blinking text
  are now painted, and block and underline carets cover both cells of a wide
  glyph instead of sitting half a cell off.
- A mouse selection stays on its text when output scrolls the viewport, copying
  the visible part rather than whatever moved into the old rows, and wide glyphs
  (CJK, emoji) select as one word; a drag across a wide glyph covers the whole
  glyph, and trimming the scrollback drops the active selection instead of
  rebinding it to newer text.
- A multiline paste confirmation now pastes into the pane it was raised over,
  not whichever tab is active when Return is pressed.
- Dragging a tab to a new position keeps close/rename/tab-menu prompts and a
  pending paste pointing at the same tab; Duplicate Tab acts on the tab the menu
  was opened on.
- The Settings page reflows at narrow panel widths instead of overlapping its
  labels and clipping controls; it stacks each label above its control below
  460 pt.

### Changed

- The four unmaintained transitive advisories from the weekly RustSec audit
  (ttf-parser, zbus_names, zvariant, zvariant_derive) are recorded as reviewed
  exceptions in `.cargo/audit.toml`, each naming the dependent that must
  migrate first.
- Building from source now requires Rust 1.88: the MSRV rises for let-chains in
  edition 2024, and `Cargo.toml`, the README and CONTRIBUTING agree on it.
- Build libghostty-vt 1.0.2 from the pinned stable source with Zig, replacing
  the nightly prebuilt binary.
- Update Rune to the 2026-11-29 dev revision (`79a187d`), adding public
  display queries, Windows window options, a cross-platform tray, and the
  latest Wayland and text fixes.
- Add the platform seam and build plumbing for Linux (X11/XWayland) and
  Windows; macOS remains the supported target while the desktop integration
  is finished.

## [0.1.0] - 2026-11-26

First public test build.

### Added

- Drop-down panel from the physical top edge, 140 ms reveal, global hotkey,
  menu-bar item, display targeting and per-display return.
- Panel placement setting: cover the menu bar at the physical top edge, or hang
  directly beneath it.
- Tabs: rename, reorder, duplicate, eight colours, pinning, session restore,
  folder-name titles, fill width, 120 pt minimum, four highlight styles,
  unread ring and OSC 9;4 progress.
- Split panes: right/down, focus cycling, exclusive pty and VT per pane.
- Terminal: libghostty-vt core, 256 colours, cursor shapes, Kitty keyboard
  protocol, IME preedit, mouse reporting, bracketed paste, selection, search,
  scrollback, OSC 7/8/9/52/133, desktop notifications.
- Cell-grid rectangles for block and box-drawing characters.
- Settings page (Panel, Terminal, Tabs, Shortcuts) with live config writes.
- Quick open (`⌘P`) over tabs, actions, settings and paths.
- `scripts/bundle.sh` and `scripts/package.sh`: versioned app bundle and
  ad-hoc-signed DMG with a Read Me and checksum.
- Build identity in Settings and the menu-bar menu, stderr logging to
  `~/Library/Logs/Sash/sash.log`, and a one-time first-run card.
- MIT licence, SPDX headers, generated third-party notices.

### Known limitations

- Ad-hoc signed, not notarized.
- Split layout is not restored across launches.
- Shell integration (OSC 133) is not installed automatically.

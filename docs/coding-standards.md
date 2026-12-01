# Coding standards

This is how Sash is written. [`CONTRIBUTING.md`](../CONTRIBUTING.md) covers the
process around a pull request; this file covers the code itself. The rules are
ours, but most of them are borrowed from terminals that have kept a large
codebase healthy for years — Ghostty, kitty, Alacritty and WezTerm — and from
the Rust API guidelines. Sources are listed at the end.

## The one rule

**Understand what you commit.** If you cannot explain a change and how it
touches the rest of the system without the tool that produced it, it is not
ready. That matters more here than in most projects: Sash runs bytes from
programs it does not control and writes to a pty, a clipboard and a socket.

## Ownership of terminal state

This is the boundary the rest of the code is organised around, and the most
common reason a change is rejected.

- libghostty-vt owns every byte of terminal state: parsing, grids, styles,
  cursor, modes, scrollback, reflow, search, OSC dispatch, and key and mouse
  encoding.
- Sash owns the shell around it: panel geometry, tabs and panes, focus,
  selection coordinates, overlays, clipboard admission and IPC.
- A feature that needs terminal state calls libghostty. If the API is missing,
  extend libghostty; do not grow a shadow grid, scrollback index, title parser
  or key encoder in `src/`.
- `src/term.rs` wraps the generated bindings and holds the render snapshot. It
  reads state; it never keeps a second copy.

[`docs/architecture.md`](architecture.md) has the module map and the rendering
model. Decisions with a real trade-off go in [`docs/adr/`](adr/).

## Rust

- **Formatting:** `cargo fmt`. There is no `rustfmt.toml`; the defaults are the
  standard. Do not reformat files a change does not touch.
- **Lints:** `cargo clippy --all-targets -- -D warnings`. Fix the lint instead of
  allowing it. A local `#[allow(...)]` needs a comment on the line above giving
  the reason; no crate-level allows.
- **Toolchain:** stable Rust, edition 2024, MSRV 1.88 from `Cargo.toml`
  (let-chains in edition 2024 need it). No nightly features.
- **Names:** name things in this domain — `vt`, `pane`, `reveal`, `strip` — not
  `Manager`, `Helper` or `Util`. A name that needs a comment to explain it is
  the wrong name.
- **Visibility:** module items are private or `pub(crate)`; `pub` is for what
  `src/lib.rs` exposes to `main.rs` and the integration tests.
- **Modules are vertical slices.** Logic that can be tested without the UI
  belongs in its own module (`selection`, `split`, `textops`, `config`), not in
  `app.rs`. `app.rs` is large because it coordinates the UI; it is not the home
  for new algorithms.
- **Imports:** `std` first, then external crates, then `crate::`. No glob
  imports outside tests.
- **Comments:** `//` explains *why*, `///` documents an item, `//!` opens a
  module with its purpose. Full sentences, punctuation at the end (Alacritty's
  rule). A comment that restates the code is deleted, not shortened.
- **Borrow, don't clone.** A clone added to satisfy the borrow checker is a
  signal to restructure. A clone that moves state across a thread boundary
  needs a comment saying which side owns it.

## Errors and panics

- Return `Result` at IO and process edges. `anyhow::Context` belongs in the pty
  layer, where the caller reports one line to the log.
- `unwrap()` and `expect()` are for tests and for invariants fixed before the
  app starts (`OnceLock` boot state). They are never for config, pty output,
  clipboard content, IPC messages or FFI results.
- An `expect` in runtime code names the invariant. `expect("boot")` is
  acceptable only because `BOOT` is set in `run` before any view exists.
- **Never panic across FFI.** A callback from libghostty or AppKit returns the
  documented default and logs; a panic there unwinds into C.
- Config and session parsing is recoverable: fall back to defaults, log the path
  and the error, and never overwrite a file that could not be read.

## Unsafe

- `unsafe` lives in FFI glue only: `src/term.rs` and `src/term/` (libghostty
  callbacks, the key encoder, `tcgetpgrp`, `proc_pidinfo`), `src/platform/`
  (AppKit), `src/ffi.rs` (generated bindings), the `dup2` in `src/lib.rs` and
  the raw-binding test in `tests/link.rs`.
- Keep each block as small as possible and put a safe wrapper around it.
- Every new block gets a `// SAFETY:` comment naming the invariant it relies on:
  pointer validity, thread, lifetime or ownership.
- Pointers handed back by libghostty are valid only for the duration of the
  call; copy anything that outlives it.
- No `transmute` when a pointer cast or `from_raw_parts` expresses the same
  thing.

## Security

Sash runs arbitrary programs, so their output is hostile input.

- Pass pty bytes to libghostty; do not re-parse escape sequences in Sash.
- OSC 52 clipboard writes stay opt-in (`clipboard_write`) and capped. Links open
  only on an explicit ⌘-click, and only `http(s)` targets.
- Paste strips control bytes in both bracketed and unbracketed mode, and a
  paste that spans lines asks first and says how many lines it will insert.
- Never build a shell command from terminal text. Use `Command` with separate
  arguments.
- IPC: the socket is `0600` inside a `0700` config directory, every connection
  is token-checked, and the token never appears in a notification, a log line or
  an argument. A new endpoint gets the same checks as the existing ones.
- Write files under the config directory (`~/.config/sash`, or
  `$XDG_CONFIG_HOME`) and the log directory (`~/Library/Logs/Sash` on macOS,
  `$XDG_STATE_HOME/sash` elsewhere), and write config and session files
  atomically (temporary file, fsync, rename). The one exception is the
  shell-integration installer: it appends a marked block to an rc file, only
  when the user presses the install button.
- Never log clipboard contents, the IPC token, or the bytes of a paste.

The reporting policy is in [`SECURITY.md`](../SECURITY.md).

## UI and layout

- Every visible change needs a headless snapshot in the pull request:

  ```sh
  SASH_DEMO=1 SASH_SHOW=1 SASH_NO_TRAY=1 cargo run -- --snap out.png
  ```

- The window must work at 320 pt wide. Stack or wrap before clipping; a control
  that disappears at the minimum width is a bug.
- Prefer overflow to shrinking a control below its usable size, the way the tab
  strip keeps its 120 pt minimum instead of squeezing titles to nothing.
- Terminal content is state, not an entrance: runs use `Transition::none()`, or
  a redraw smears old glyphs across the new frame.
- In dialogs and text fields, chords are routed deliberately. `⌘A`, `⌘C` and
  `⌘V` belong to the field; `⌘Q`, `⌘W` and the rest go to the app. Adding a
  chord means deciding which side owns it, and testing both.
- Paint-path changes stay inside the 60 fps budget (16 ms). Rune paces frames
  to the display, so a view that costs more than a frame shows up as input lag
  while output scrolls; drag a full screen of output after a change.

## Tests

- Unit tests live in `#[cfg(test)] mod tests` at the bottom of the module they
  cover. Cross-module behaviour goes in `tests/`.
- Drive the terminal with byte strings, not a real shell: no sleeps, no network,
  no dependency on the user's environment.
- Test names state the behaviour: `drag_forward_is_a_linear_range`, not
  `test_3`.
- A bug fix includes a regression test that fails before the fix.
- `cargo test` must pass on macOS and Linux. Windows is build-checked only
  (`cargo check --all-targets`), but platform code still has to compile there.

## Logging

- Log to stderr with the `sash:` prefix, one line per event, and only at
  startup, shutdown, recovery and errors.
- Never log per frame, per byte or per keystroke. `poll` wakes on pty output
  and on explicit frame requests, not on a fixed clock, and a human reads the
  log.
- Startup logs the build label. Keep it: it is the first line of every bug
  report.

## Dependencies and licences

- Every crate is MIT-compatible and stays that way. A new dependency is a design
  decision: say why in the pull request and check the licence.
- Regenerate notices whenever `Cargo.lock` changes:
  `cargo about generate about.hbs -o THIRD-PARTY.html`.
- CI runs `reuse lint`, gitleaks and a RustSec audit. A yanked or vulnerable
  crate fails the branch; do not pin around it without a note in the pull
  request.
- An unmaintained transitive crate is not forked or pinned around silently.
  Record it in `.cargo/audit.toml` with the dependent that must migrate first,
  and remove the entry when that dependent does. Unmaintained is the only
  category that may be ignored; a vulnerability is fixed or removed.

## Documentation

- User-visible changes get a line under `Unreleased` in `CHANGELOG.md`, in the
  user's terms rather than the implementation's.
- A new or changed chord goes in the README keyboard table.
- A decision with a real trade-off gets an ADR in `docs/adr/`: status, date,
  decision and the alternatives that were rejected.
- A new module goes in the table in `docs/architecture.md`.

## Commits

- One logical change per commit. If the subject needs "and", split it.
- Single-line conventional subject, 72 characters at most:
  `fix: keep the strip visible with one pinned tab`. Types: `feat`, `fix`,
  `docs`, `refactor`, `test`, `chore`, `ci`, `build`.
- No signatures and no generated trailers.
- A fix does not carry a reformat, a rename or a dependency bump. Those are
  separate commits, and usually a separate pull request.
- The tree is clean and CI is green before anything is pushed to `main`.

## Review checklist

- [ ] You can explain the change, its edge cases and its blast radius.
- [ ] No new terminal state outside libghostty-vt.
- [ ] Every new `unsafe` block has a `// SAFETY:` reason.
- [ ] Pty output, paste, links and IPC messages are treated as hostile.
- [ ] A regression test covers the bug, or a snapshot covers the UI.
- [ ] `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and
      `cargo test` pass.
- [ ] `CHANGELOG.md`, the README table and `docs/architecture.md` are current.
- [ ] The diff contains only the files the change needs.

## References

- Ghostty: [`CONTRIBUTING.md`](https://github.com/ghostty-org/ghostty/blob/main/CONTRIBUTING.md),
  [`HACKING.md`](https://github.com/ghostty-org/ghostty/blob/main/HACKING.md),
  [`AI_POLICY.md`](https://github.com/ghostty-org/ghostty/blob/main/AI_POLICY.md),
  [`AGENTS.md`](https://github.com/ghostty-org/ghostty/blob/main/AGENTS.md).
- kitty: [`CONTRIBUTING.md`](https://github.com/kovidgoyal/kitty/blob/master/CONTRIBUTING.md),
  [`SECURITY.md`](https://github.com/kovidgoyal/kitty/blob/master/SECURITY.md).
- Alacritty: [`CONTRIBUTING.md`](https://github.com/alacritty/alacritty/blob/master/CONTRIBUTING.md)
  (formatting, comment punctuation, changelog discipline).
- WezTerm: [`CONTRIBUTING.md`](https://github.com/wezterm/wezterm/blob/main/CONTRIBUTING.md)
  (tests and documentation with behaviour changes).
- [Rust API guidelines](https://rust-lang.github.io/api-guidelines/) and
  [RustSec](https://rustsec.org/).

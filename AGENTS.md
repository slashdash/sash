# Agent guide

Sash is a macOS drop-down terminal: a Rust shell around Rune (window, UI, tray)
and libghostty-vt (every byte of terminal state), with a `0600` Unix socket for
external commands. Read [`docs/coding-standards.md`](docs/coding-standards.md);
it is the long form of the rules below.

## Commands

- Build: `cargo build` (debug), `scripts/bundle.sh` for `dist/Sash.app`.
- Focused test: `cargo test <name>`. Full suite: `cargo test`.
- Lint: `cargo clippy --all-targets -- -D warnings`.
- Format: `cargo fmt`, checked with `cargo fmt --check`.
- Notices after a dependency change: `cargo about generate about.hbs -o THIRD-PARTY.html`.
- Headless UI: `SASH_DEMO=1 SASH_SHOW=1 SASH_NO_TRAY=1 cargo run -- --snap out.png`
  (`--tree` prints the element tree; `SASH_SETTINGS=1` opens settings,
  `SASH_PASTE` opens the paste prompt).
- The first build needs `scripts/fetch-libghostty.sh` once; it builds
  libghostty-vt 1.0.2 with Zig.

## Layout

`src/term.rs` wraps libghostty; `src/app.rs` is the UI coordinator and the only
place tabs, panes, overlays and input routing live. `src/selection.rs`,
`src/split.rs`, `src/textops.rs` and `src/config.rs` are pure logic with their
own tests. `src/lib.rs` wires the app; `src/platform/` holds per-desktop
geometry; `src/ipc.rs` is the socket client and listener. The full table is in
`docs/architecture.md`.

## Invariants

- Terminal state lives in libghostty-vt. Do not add a shadow grid, scrollback
  index, title parser, style model or key encoder to Sash.
- Sash owns panel geometry, tabs and panes, focus, selection coordinates,
  overlays, clipboard admission and IPC.
- Config and session files are written atomically; a file that cannot be read is
  never overwritten.
- The IPC socket is `0600` in a `0700` directory and token-checked. The token
  never reaches a log, a notification or an argument.
- Pty bytes, paste text, links and IPC messages are hostile input.
- Every new `unsafe` block has a `// SAFETY:` comment. Do not panic across FFI.

## Guardrails

- Do not commit, push, tag, publish or install unless the user asks in that
  turn. When asked to commit: one logical change, single-line conventional
  subject, no signature.
- Keep the diff to the files the task needs. No drive-by reformatting, renames
  or dependency bumps.
- Do not add a dependency without asking.
- Do not edit `vendor/`, `dist/`, `.opencode/` or generated notices.
- Do not rewrite history or delete files you did not create.
- Run the narrowest relevant check and report it as `command → result`. A UI
  change also gets a snapshot.

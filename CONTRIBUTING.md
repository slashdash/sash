# Contributing to Sash

Thanks for helping. Small, focused changes are easiest to review.

## Before you start

- Read [`docs/coding-standards.md`](docs/coding-standards.md). It is the code
  standard, not a suggestion.
- For a bug, open an issue with the build number from **Settings**, your macOS
  version, and the relevant lines from `~/Library/Logs/Sash/sash.log`.
- For a feature with a real trade-off (a new dependency, a layout model, a change
  to what Sash owns versus libghostty), open an issue first. Decisions that stick
  are recorded in [`docs/adr/`](docs/adr/).

## Setup

```sh
git clone https://github.com/slashdash/sash.git
cd sash
scripts/fetch-libghostty.sh
cargo run --release
```

macOS 12+, Rust 1.88+ (edition 2024), Zig 0.17+, and the Xcode command-line
tools are required. `scripts/fetch-libghostty.sh` builds libghostty-vt 1.0.2
from source on first run. Rune is pinned to a `dev` revision and the first build
takes a few minutes.

## Checks

Every pull request should pass:

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

CI runs the same on macOS and Linux; Windows is build-checked only. If you
change dependency licences or add a crate, regenerate the notices:

```sh
cargo about generate about.hbs -o THIRD-PARTY.html
```

## Tests and snapshots

- A bug fix comes with a regression test that fails before the fix.
- A visible change comes with a headless snapshot, and the pull request says
  which window width it was taken at:

```sh
SASH_DEMO=1 SASH_SHOW=1 SASH_NO_TRAY=1 cargo run -- --snap out.png
```

## Style

The short version; [`docs/coding-standards.md`](docs/coding-standards.md) is the
full one.

- Match the surrounding code; comments explain *why*, not *what*.
- Keep terminal state in libghostty-vt. Sash must not grow a shadow grid,
  scrollback index, title parser or key encoder.
- Treat pty output as hostile: no shell interpolation, opt-in clipboard writes,
  control bytes stripped from paste.
- One logical change per commit, single-line conventional subject
  (`fix: keep the strip visible with one pinned tab`).

## AI assistance

This project is developed with AI assistance, and contributions made with it are
welcome. Two rules apply, following Ghostty's policy:

- **Disclose it.** Say which tool you used and what it helped with.
- **Understand it.** You must be able to explain the change and its edge cases
  without the tool. Agent output nobody has read will be closed.

Generated code gets the same standards, tests and review as anything else.

## Licence

Sash is MIT licensed. By contributing you agree that your contribution is
licensed under the same terms; no CLA is required. Add no code you cannot
license that way.

// SPDX-FileCopyrightText: 2026 Sash contributors
// SPDX-License-Identifier: MIT

//! Raw bindings to libghostty-vt, generated at build time from the shipped headers.

// Scoped to the generated C bindings included below: their names follow the C
// headers, so the Rust naming lints would fire on nearly every line. Nothing
// else in Sash is covered by this allow.
#![allow(
    non_upper_case_globals,
    non_camel_case_types,
    non_snake_case,
    dead_code
)]

include!(concat!(env!("OUT_DIR"), "/ghostty_vt.rs"));

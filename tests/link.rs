// SPDX-FileCopyrightText: 2026 Sash contributors
// SPDX-License-Identifier: MIT

use sash::ffi;

#[test]
fn links_against_libghostty_vt() {
    // SAFETY: `ghostty_version` returns a non-null, NUL-terminated string owned by
    // the library and valid while it is loaded; this only reads it.
    unsafe {
        let v = std::ffi::CStr::from_ptr(ffi::ghostty_version());
        let v = v.to_str().unwrap();
        assert!(!v.is_empty(), "version string is empty");
        println!("libghostty-vt {v}");
    }
}

// SPDX-FileCopyrightText: 2026 Sash contributors
// SPDX-License-Identifier: MIT

//! Rune key events -> the bytes a pty program expects, via libghostty-vt's encoder.

use rune::{Key, KeyEvent, Mods};

use crate::ffi;

use super::Vt;

pub(crate) fn encode(vt: &mut Vt, ev: &KeyEvent, base: Option<char>) -> Vec<u8> {
    // macOS composes Option into the text (Option+B arrives as "∫"), but with
    // option-as-alt the pty must see ESC followed by the key's base character.
    // Rune passes that character in `base`, so present it as the key identity:
    // physical key, unshifted codepoint, and text.
    let alt_base = base.filter(|_| alt_means_escape(ev));
    let key = alt_base
        .and_then(mapped_char_key)
        .or_else(|| map_key(&ev.key));
    let Some(key) = key else {
        return Vec::new();
    };
    let composed = match &ev.key {
        Key::Text(s) => Some(s.as_str()),
        _ => None,
    };
    let base_text = alt_base.map(|c| {
        let c = if ev.mods.shift { shifted(c) } else { c };
        c.to_string()
    });
    let text = base_text.as_deref().or(composed);
    let consumed = consumed_mods(ev, text, base);
    let unshifted = base
        .map(|c| c as u32)
        .or_else(|| text.and_then(|t| t.chars().next()).map(unshifted_codepoint));

    let mods = mods_bits(ev.mods);
    let (encoder, event, key_text) = vt.raw();

    // SAFETY: `encoder`, `event` and `key_text` come from `vt.raw()`, whose
    // `&mut Vt` borrow keeps them live for this block. Each option value points
    // at a local that outlives its `set` call, which reads it immediately. `buf`
    // and `big` are owned buffers passed with their exact lengths; libghostty
    // writes at most that many bytes and reports the needed size in `written` on
    // `OUT_OF_SPACE`. The event keeps the `key_text` pointer without copying, so
    // `fill_text` rewrites it before each encode and nothing reads it in between.
    unsafe {
        // libghostty only adds the Alt escape prefix when DEC mode 1036 is on,
        // which a shell may never enable, so option-as-alt alone would yield the
        // bare text. Sash treats Option as Alt, so force both options for this
        // event; the next encode_key resets them from the terminal.
        if alt_base.is_some() {
            let prefix: u8 = 1;
            let _ = ffi::ghostty_key_encoder_set(
                encoder,
                ffi::GHOSTTY_KEY_ENCODER_OPT_ALT_ESC_PREFIX,
                &prefix as *const u8 as *const std::ffi::c_void,
            );
            let as_alt: ffi::GhosttyOptionAsAlt = ffi::GHOSTTY_OPTION_AS_ALT_TRUE;
            let _ = ffi::ghostty_key_encoder_set(
                encoder,
                ffi::GHOSTTY_KEY_ENCODER_OPT_MACOS_OPTION_AS_ALT,
                &as_alt as *const ffi::GhosttyOptionAsAlt as *const std::ffi::c_void,
            );
        }
        let _ = ffi::ghostty_key_event_set_action(event, ffi::GHOSTTY_KEY_ACTION_PRESS);
        let _ = ffi::ghostty_key_event_set_key(event, key);
        let _ = ffi::ghostty_key_event_set_mods(event, mods);
        let _ = ffi::ghostty_key_event_set_consumed_mods(event, consumed);
        // libghostty-vt keeps the pointer instead of copying, so the bytes live in
        // `Vt::key_text` and are only reused by the next encode.
        let bytes = fill_text(key_text, text);
        let _ = ffi::ghostty_key_event_set_utf8(event, bytes);
        let _ = ffi::ghostty_key_event_set_unshifted_codepoint(event, unshifted.unwrap_or(0));

        let mut buf = [0u8; 128];
        let mut written = 0usize;
        let mut r = ffi::ghostty_key_encoder_encode(
            encoder,
            event,
            buf.as_mut_ptr(),
            buf.len(),
            &mut written,
        );
        if r == ffi::GHOSTTY_OUT_OF_SPACE {
            let mut big = vec![0u8; written];
            r = ffi::ghostty_key_encoder_encode(
                encoder,
                event,
                big.as_mut_ptr(),
                big.len(),
                &mut written,
            );
            if r == ffi::GHOSTTY_SUCCESS {
                return big[..written].to_vec();
            }
            return Vec::new();
        }
        if r != ffi::GHOSTTY_SUCCESS {
            return Vec::new();
        }
        buf[..written].to_vec()
    }
}

/// Copy `text` into the event's backing buffer and point libghostty at it. The
/// buffer is cleared for non-text keys. libghostty-vt does not copy what it is given,
/// so the returned string is valid only while `key_text` lives and keeps its allocation.
fn fill_text(key_text: &mut Vec<u8>, text: Option<&str>) -> ffi::GhosttyString {
    key_text.clear();
    if let Some(text) = text {
        key_text.extend_from_slice(text.as_bytes());
    }
    if key_text.is_empty() {
        ffi::GhosttyString::default()
    } else {
        ffi::GhosttyString {
            ptr: key_text.as_ptr(),
            len: key_text.len(),
        }
    }
}

fn mods_bits(m: Mods) -> ffi::GhosttyMods {
    let mut bits = 0u16;
    if m.shift {
        bits |= ffi::GHOSTTY_MODS_SHIFT as u16;
    }
    if m.ctrl {
        bits |= ffi::GHOSTTY_MODS_CTRL as u16;
    }
    if m.alt {
        bits |= ffi::GHOSTTY_MODS_ALT as u16;
    }
    if m.cmd || m.logo {
        bits |= ffi::GHOSTTY_MODS_SUPER as u16;
    }
    bits
}

/// The modifiers the typed text already accounts for, so the encoder does not
/// repeat them: Shift when it changed the character and Ctrl is not held.
///
/// A terminal's text is the layout's output with Shift applied, so under the Kitty
/// keyboard protocol the encoder must send that text rather than a CSI-u sequence
/// naming the base key. Without this, Shift+Backslash (a pipe) becomes
/// `CSI 124;2u`, which fish and other Kitty-aware readers drop.
fn consumed_mods(ev: &KeyEvent, text: Option<&str>, base: Option<char>) -> ffi::GhosttyMods {
    let Some(text) = text.filter(|t| !t.chars().any(char::is_control)) else {
        return 0;
    };
    let differs = base.is_none_or(|base| text != base.to_string());
    let mut bits = 0u16;
    if ev.mods.shift && !ev.mods.ctrl && differs {
        bits |= ffi::GHOSTTY_MODS_SHIFT as u16;
    }
    bits
}

/// The US-layout character a physical key types with Shift, matching the
/// layout assumption in `char_key`. Sash already hard-codes US positions; a
/// non-US layout supplies the base through `key_base` and this keeps the
/// common shifted forms intact for legacy (non-Kitty) encoders.
fn shifted(c: char) -> char {
    match c {
        'a'..='z' => c.to_ascii_uppercase(),
        '0' => ')',
        '1' => '!',
        '2' => '@',
        '3' => '#',
        '4' => '$',
        '5' => '%',
        '6' => '^',
        '7' => '&',
        '8' => '*',
        '9' => '(',
        '`' => '~',
        '-' => '_',
        '=' => '+',
        '[' => '{',
        ']' => '}',
        '\\' => '|',
        ';' => ':',
        '\'' => '"',
        ',' => '<',
        '.' => '>',
        '/' => '?',
        other => other,
    }
}

/// Whether Option stands in for Alt on this event, so the key's base character
/// is what the pty must receive. Cmd and Ctrl chords stay app-owned.
fn alt_means_escape(ev: &KeyEvent) -> bool {
    ev.mods.alt && !ev.mods.ctrl && !ev.mods.cmd && !ev.mods.logo && matches!(ev.key, Key::Text(_))
}

fn mapped_char_key(c: char) -> Option<ffi::GhosttyKey> {
    let key = char_key(c);
    (key != ffi::GHOSTTY_KEY_UNIDENTIFIED).then_some(key)
}

fn unshifted_codepoint(c: char) -> u32 {
    let c = c.to_ascii_lowercase();
    c as u32
}

fn map_key(key: &Key) -> Option<ffi::GhosttyKey> {
    use ffi::*;
    Some(match key {
        Key::Text(s) => {
            let mut chars = s.chars();
            let first = chars.next()?;
            if chars.next().is_some() {
                GHOSTTY_KEY_UNIDENTIFIED
            } else {
                char_key(first)
            }
        }
        // Cmd chords belong to the app shell (tabs, copy, paste), never the pty.
        Key::Command(_) => return None,
        Key::Enter => GHOSTTY_KEY_ENTER,
        Key::Backspace => GHOSTTY_KEY_BACKSPACE,
        Key::Delete => GHOSTTY_KEY_DELETE,
        Key::Left => GHOSTTY_KEY_ARROW_LEFT,
        Key::Right => GHOSTTY_KEY_ARROW_RIGHT,
        Key::Up => GHOSTTY_KEY_ARROW_UP,
        Key::Down => GHOSTTY_KEY_ARROW_DOWN,
        Key::Home => GHOSTTY_KEY_HOME,
        Key::End => GHOSTTY_KEY_END,
        Key::PageUp => GHOSTTY_KEY_PAGE_UP,
        Key::PageDown => GHOSTTY_KEY_PAGE_DOWN,
        Key::Insert => GHOSTTY_KEY_INSERT,
        Key::PrintScreen => GHOSTTY_KEY_PRINT_SCREEN,
        Key::ScrollLock => GHOSTTY_KEY_SCROLL_LOCK,
        Key::Pause => GHOSTTY_KEY_PAUSE,
        Key::Escape => GHOSTTY_KEY_ESCAPE,
        Key::Tab => GHOSTTY_KEY_TAB,
        Key::ContextMenu => GHOSTTY_KEY_CONTEXT_MENU,
        Key::Function(n) => function_key(*n)?,
        Key::Modifier { .. } => return None,
        _ => return None,
    })
}

fn function_key(n: u8) -> Option<ffi::GhosttyKey> {
    use ffi::*;
    Some(match n {
        1 => GHOSTTY_KEY_F1,
        2 => GHOSTTY_KEY_F2,
        3 => GHOSTTY_KEY_F3,
        4 => GHOSTTY_KEY_F4,
        5 => GHOSTTY_KEY_F5,
        6 => GHOSTTY_KEY_F6,
        7 => GHOSTTY_KEY_F7,
        8 => GHOSTTY_KEY_F8,
        9 => GHOSTTY_KEY_F9,
        10 => GHOSTTY_KEY_F10,
        11 => GHOSTTY_KEY_F11,
        12 => GHOSTTY_KEY_F12,
        13 => GHOSTTY_KEY_F13,
        14 => GHOSTTY_KEY_F14,
        15 => GHOSTTY_KEY_F15,
        16 => GHOSTTY_KEY_F16,
        17 => GHOSTTY_KEY_F17,
        18 => GHOSTTY_KEY_F18,
        19 => GHOSTTY_KEY_F19,
        20 => GHOSTTY_KEY_F20,
        21 => GHOSTTY_KEY_F21,
        22 => GHOSTTY_KEY_F22,
        23 => GHOSTTY_KEY_F23,
        24 => GHOSTTY_KEY_F24,
        _ => return None,
    })
}

/// The physical key a produced character sits on (US layout), plus the character's
/// codepoint for the kitty protocol's "unshifted key" field.
fn char_key(c: char) -> ffi::GhosttyKey {
    use ffi::*;
    match c {
        'a'..='z' | 'A'..='Z' => letter_key(c.to_ascii_lowercase()),
        '0' => GHOSTTY_KEY_DIGIT_0,
        '1' | '!' => GHOSTTY_KEY_DIGIT_1,
        '2' | '@' => GHOSTTY_KEY_DIGIT_2,
        '3' | '#' => GHOSTTY_KEY_DIGIT_3,
        '4' | '$' => GHOSTTY_KEY_DIGIT_4,
        '5' | '%' => GHOSTTY_KEY_DIGIT_5,
        '6' | '^' => GHOSTTY_KEY_DIGIT_6,
        '7' | '&' => GHOSTTY_KEY_DIGIT_7,
        '8' | '*' => GHOSTTY_KEY_DIGIT_8,
        '9' | '(' => GHOSTTY_KEY_DIGIT_9,
        ')' => GHOSTTY_KEY_DIGIT_0,
        ' ' => GHOSTTY_KEY_SPACE,
        '`' | '~' => GHOSTTY_KEY_BACKQUOTE,
        '-' | '_' => GHOSTTY_KEY_MINUS,
        '=' | '+' => GHOSTTY_KEY_EQUAL,
        '[' | '{' => GHOSTTY_KEY_BRACKET_LEFT,
        ']' | '}' => GHOSTTY_KEY_BRACKET_RIGHT,
        '\\' | '|' => GHOSTTY_KEY_BACKSLASH,
        ';' | ':' => GHOSTTY_KEY_SEMICOLON,
        '\'' | '"' => GHOSTTY_KEY_QUOTE,
        ',' | '<' => GHOSTTY_KEY_COMMA,
        '.' | '>' => GHOSTTY_KEY_PERIOD,
        '/' | '?' => GHOSTTY_KEY_SLASH,
        _ => GHOSTTY_KEY_UNIDENTIFIED,
    }
}

fn letter_key(c: char) -> ffi::GhosttyKey {
    use ffi::*;
    match c {
        'a' => GHOSTTY_KEY_A,
        'b' => GHOSTTY_KEY_B,
        'c' => GHOSTTY_KEY_C,
        'd' => GHOSTTY_KEY_D,
        'e' => GHOSTTY_KEY_E,
        'f' => GHOSTTY_KEY_F,
        'g' => GHOSTTY_KEY_G,
        'h' => GHOSTTY_KEY_H,
        'i' => GHOSTTY_KEY_I,
        'j' => GHOSTTY_KEY_J,
        'k' => GHOSTTY_KEY_K,
        'l' => GHOSTTY_KEY_L,
        'm' => GHOSTTY_KEY_M,
        'n' => GHOSTTY_KEY_N,
        'o' => GHOSTTY_KEY_O,
        'p' => GHOSTTY_KEY_P,
        'q' => GHOSTTY_KEY_Q,
        'r' => GHOSTTY_KEY_R,
        's' => GHOSTTY_KEY_S,
        't' => GHOSTTY_KEY_T,
        'u' => GHOSTTY_KEY_U,
        'v' => GHOSTTY_KEY_V,
        'w' => GHOSTTY_KEY_W,
        'x' => GHOSTTY_KEY_X,
        'y' => GHOSTTY_KEY_Y,
        'z' => GHOSTTY_KEY_Z,
        _ => GHOSTTY_KEY_UNIDENTIFIED,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shift_backslash_types_a_pipe_under_the_kitty_protocol() {
        // fish enables Kitty flags 5 and drops a CSI-u Shift+|, so the encoder must
        // send the text the layout typed.
        let mut vt = Vt::new(80, 24, 10, 20);
        vt.write(b"\x1b[=5u");
        let ev = KeyEvent {
            key: Key::Text("|".into()),
            mods: Mods {
                shift: true,
                ..Default::default()
            },
        };
        assert_eq!(vt.encode_key(&ev, Some('\\')), b"|");
        // Even when the host cannot name the base key, the text must survive.
        assert_eq!(vt.encode_key(&ev, None), b"|");
    }

    #[test]
    fn shifted_punctuation_stays_text_under_the_kitty_protocol() {
        let mut vt = Vt::new(80, 24, 10, 20);
        vt.write(b"\x1b[=5u");
        for (text, base) in [("A", 'a'), ("!", '1'), ("?", '/'), (":", ';'), ("|", '\\')] {
            let ev = KeyEvent {
                key: Key::Text(text.into()),
                mods: Mods {
                    shift: true,
                    ..Default::default()
                },
            };
            assert_eq!(vt.encode_key(&ev, Some(base)), text.as_bytes(), "{text}");
        }
    }

    #[test]
    fn shift_space_keeps_its_modifier_under_the_kitty_protocol() {
        let mut vt = Vt::new(80, 24, 10, 20);
        vt.write(b"\x1b[=5u");
        let ev = KeyEvent {
            key: Key::Text(" ".into()),
            mods: Mods {
                shift: true,
                ..Default::default()
            },
        };
        assert_eq!(vt.encode_key(&ev, Some(' ')), b"[32;2u");
    }

    #[test]
    fn option_shift_keeps_the_shifted_base() {
        let mut vt = Vt::new(80, 24, 10, 20);
        let ev = KeyEvent {
            key: Key::Text("ı".into()),
            mods: Mods {
                alt: true,
                shift: true,
                ..Default::default()
            },
        };
        assert_eq!(vt.encode_key(&ev, Some('b')), b"\x1bB");
        let digit = KeyEvent {
            key: Key::Text("⁄".into()),
            mods: Mods {
                alt: true,
                shift: true,
                ..Default::default()
            },
        };
        assert_eq!(vt.encode_key(&digit, Some('1')), b"\x1b!");
    }

    #[test]
    fn option_under_kitty_reports_the_base_key() {
        let mut vt = Vt::new(80, 24, 10, 20);
        vt.write(b"\x1b[=5u");
        let ev = KeyEvent {
            key: Key::Text("∫".into()),
            mods: Mods {
                alt: true,
                ..Default::default()
            },
        };
        assert_eq!(vt.encode_key(&ev, Some('b')), b"\x1b[98;3u");
        let shifted_ev = KeyEvent {
            key: Key::Text("ı".into()),
            mods: Mods {
                alt: true,
                shift: true,
                ..Default::default()
            },
        };
        // Kitty reports the alternate (Shift) key alongside the base key.
        assert_eq!(vt.encode_key(&shifted_ev, Some('b')), b"\x1b[98:66;4u");
    }

    #[test]
    fn option_as_alt_sends_the_base_character() {
        // macOS reports Option+B as the composed "∫"; with option-as-alt the pty
        // must see ESC followed by the physical key's base character.
        let mut vt = Vt::new(80, 24, 10, 20);
        let alt = Mods {
            alt: true,
            ..Default::default()
        };
        let option_b = KeyEvent {
            key: Key::Text("∫".into()),
            mods: alt,
        };
        assert_eq!(vt.encode_key(&option_b, Some('b')), b"\x1bb");
        for (composed, base) in [("¡", '1'), ("≤", ','), ("÷", '/')] {
            let ev = KeyEvent {
                key: Key::Text(composed.into()),
                mods: alt,
            };
            let mut want = vec![0x1b];
            want.extend_from_slice(base.to_string().as_bytes());
            assert_eq!(vt.encode_key(&ev, Some(base)), want, "Option+{base}");
        }
        // Without Option the text passes through untouched.
        let plain = KeyEvent {
            key: Key::Text("b".into()),
            mods: Mods::default(),
        };
        assert_eq!(vt.encode_key(&plain, Some('b')), b"b");
        // Cmd chords belong to the app, not the pty.
        let cmd = KeyEvent {
            key: Key::Command('b'),
            mods: Mods {
                cmd: true,
                ..Default::default()
            },
        };
        assert!(vt.encode_key(&cmd, None).is_empty());
    }

    #[test]
    fn key_text_reuses_its_buffer_and_clears_for_non_text_keys() {
        let mut key_text = Vec::new();
        let text = fill_text(&mut key_text, Some("é"));
        assert_eq!(
            // SAFETY: `fill_text` pointed `text` at `key_text`, so `ptr` covers
            // `len` initialised bytes that live as long as `key_text`.
            unsafe { std::slice::from_raw_parts(text.ptr, text.len) },
            "é".as_bytes()
        );
        let capacity = key_text.capacity();

        let cleared = fill_text(&mut key_text, None);
        assert!(cleared.ptr.is_null());
        assert_eq!(cleared.len, 0);
        assert_eq!(
            key_text.capacity(),
            capacity,
            "the buffer must be reused, not replaced"
        );

        let text = fill_text(&mut key_text, Some("a"));
        assert_eq!(
            // SAFETY: `fill_text` pointed `text` at `key_text`, so `ptr` covers
            // `len` initialised bytes that live as long as `key_text`.
            unsafe { std::slice::from_raw_parts(text.ptr, text.len) },
            b"a"
        );
        assert_eq!(key_text.capacity(), capacity);
    }
}

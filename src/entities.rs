//! character reference decoding: named entities via the generated table,
//! numeric via direct parse.

use std::borrow::Cow;

include!("entities_table.rs");

/// Try to parse a character reference at the start of `s` (s[0] == '&').
/// Returns (bytes consumed, decoded text).
pub(crate) fn try_entity(s: &[u8]) -> Option<(usize, Cow<'static, str>)> {
    if s.len() < 3 {
        return None;
    }
    if s[1] == b'#' {
        let hex = matches!(s.get(2), Some(&b'x') | Some(&b'X'));
        let ds = if hex { 3 } else { 2 };
        let max_digits = if hex { 6 } else { 7 };
        let radix = if hex { 16 } else { 10 };
        let mut i = ds;
        let mut val: u32 = 0;
        while i < s.len() && i - ds < max_digits {
            let Some(d) = (s[i] as char).to_digit(radix) else { break };
            val = val * radix + d; // overflow impossible within digit caps
            i += 1;
        }
        if i == ds || i >= s.len() || s[i] != b';' {
            return None;
        }
        let ch = match char::from_u32(val) {
            Some(c) if c != '\0' => c,
            _ => '\u{FFFD}',
        };
        Some((i + 1, Cow::Owned(ch.to_string())))
    } else if s[1].is_ascii_alphabetic() {
        let mut i = 1;
        while i < s.len() && i < 33 && s[i].is_ascii_alphanumeric() {
            i += 1;
        }
        if i >= s.len() || s[i] != b';' {
            return None;
        }
        let name = std::str::from_utf8(&s[1..i]).ok()?;
        let idx = NAMED_ENTITIES
            .binary_search_by(|(n, _)| n.as_bytes().cmp(name.as_bytes()))
            .ok()?;
        Some((i + 1, Cow::Borrowed(NAMED_ENTITIES[idx].1)))
    } else {
        None
    }
}

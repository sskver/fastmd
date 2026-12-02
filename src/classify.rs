//! tests that say what a line starts: list markers, thematic breaks, setext underlines, whether a block may interrupt a paragraph

use super::*;

/// `===` or `---` (a pure run of one char, trailing whitespace ok) under a
/// paragraph line
pub(crate) fn is_setext_underline(rest: &[u8]) -> bool {
    let c = match rest.first() {
        Some(b'=') | Some(b'-') => rest[0],
        _ => return false,
    };
    let run = byte_run(rest, c);
    rest[run..].iter().all(|&b| b == b' ' || b == b'\t' || b == b'\r')
}

pub(crate) fn is_thematic(rest: &[u8]) -> bool {
    let c = rest[0];
    if c != b'-' && c != b'*' && c != b'_' {
        return false;
    }
    // one SIMD pass finds the first byte that is neither the marker char
    // nor a space: any such byte kills the break
    if inline::simd_find_not(rest, 0, [c, b' ', b'\t', b'\r']) != rest.len() {
        return false;
    }
    let mut count = 0;
    for &b in rest {
        if b == c {
            count += 1;
            if count >= 3 {
                return true;
            }
        }
    }
    false
}


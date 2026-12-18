//! line, column and whitespace helpers shared by the block stage

use super::*;

#[inline]
pub(crate) fn line_end(src: &[u8], from: usize) -> usize {
    inline::simd_find(src, from, [b'\n'; 1])
}

pub(crate) fn byte_run(s: &[u8], b: u8) -> usize {
    let mut i = 0;
    while i < s.len() && s[i] == b {
        i += 1;
    }
    i
}

/// length of the run of `b` that starts `s` if it is at least 3 long (a code
/// fence), else 0. most lines that start with a backtick open a code span,
/// not a fence: turn those away before counting byte by byte
#[inline]
pub(crate) fn fence_run(s: &[u8], b: u8) -> usize {
    if s.len() < 3 || s[0] != b || s[1] != b || s[2] != b {
        return 0;
    }
    3 + byte_run(&s[3..], b)
}

pub(crate) fn byte_run_rev(s: &[u8], b: u8) -> usize {
    let mut i = 0;
    while i < s.len() && s[s.len() - 1 - i] == b {
        i += 1;
    }
    i
}

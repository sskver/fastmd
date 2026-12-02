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

pub(crate) fn byte_run_rev(s: &[u8], b: u8) -> usize {
    let mut i = 0;
    while i < s.len() && s[s.len() - 1 - i] == b {
        i += 1;
    }
    i
}

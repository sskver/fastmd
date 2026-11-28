//! line, column and whitespace helpers shared by the block stage

use super::*;

#[inline]
pub(crate) fn line_end(src: &[u8], from: usize) -> usize {
    inline::simd_find(src, from, [b'\n'; 1])
}

pub(crate) fn is_blank(line: &[u8]) -> bool {
    line.iter().all(|&b| b == b' ' || b == b'\t' || b == b'\r')
}

/// (visual indent column, byte index of the first non-whitespace byte);
/// if the index is the line length the line is blank
/// how many leading bytes of a space run are stepped one at a time before the rest is skipped a
/// block at a time: deeply nested content carries long runs of indentation, and every line of it
/// is looked at once per level
const SPACE_RUN: usize = 16;

pub(crate) fn lead(line: &[u8]) -> (usize, usize) {
    let mut col = 0;
    let mut i = 0;
    while i < line.len() {
        match line[i] {
            b' ' | b'\r' => {
                col += 1;
                i += 1;
                if i == SPACE_RUN {
                    let j = inline::simd_find_not(line, i, *b" ");
                    col += j - i;
                    i = j;
                }
            }
            b'\t' => {
                col = (col / 4 + 1) * 4;
                i += 1;
            }
            _ => break,
        }
    }
    (col, i)
}

/// visual column reached by the leading whitespace run (tabs: 4-col stops)
pub(crate) fn vis_indent(line: &[u8]) -> usize {
    lead(line).0
}

/// consume `cols` visual columns from `line` starting at column `start_col`;
/// returns (bytes consumed, spaces replacing a partial tab). Non-whitespace
/// bytes (list markers) also consume a column each.
pub(crate) fn dedent(line: &[u8], start_col: usize, cols: usize) -> (usize, usize) {
    let target = start_col + cols;
    let mut col = start_col;
    let mut i = 0;
    while i < line.len() && col < target {
        match line[i] {
            b' ' | b'\r' => {
                col += 1;
                i += 1;
            }
            b'\t' => {
                let next = (col / 4 + 1) * 4;
                if next > target {
                    return (i + 1, next - target);
                }
                col = next;
                i += 1;
            }
            _ => {
                col += 1;
                i += 1;
            }
        }
    }
    (i, 0)
}

/// walk the whitespace at `line[i..]`, which starts at relative column `col`
/// (tab stops are absolute, `base` is the column the buffer itself starts at),
/// and write the part past column `target` into `out` as spaces. whitespace
/// more than four columns past `target` is indented code content, which cmark
/// keeps as written: the walk stops there and the caller copies the rest
pub(crate) fn norm_ws(line: &[u8], mut i: usize, mut col: usize, target: usize, base: usize, out: &mut Vec<u8>) -> usize {
    let bound = target + 4;
    while i < line.len() && matches!(line[i], b' ' | b'\t' | b'\r') && col < bound {
        col = if line[i] == b'\t' { ((base + col) / 4 + 1) * 4 - base } else { col + 1 };
        i += 1;
    }
    for _ in 0..col.saturating_sub(target) {
        out.push(b' ');
    }
    i
}

/// consume `cols` visual columns of leading whitespace from `line`,
/// expanding tabs so the result's column-0 base matches the container:
/// returns the dedented content (spaces + rest) appended to `out`
pub(crate) fn dedented(line: &[u8], cols: usize, base: usize, out: &mut Vec<u8>) {
    let i = norm_ws(line, 0, 0, cols, base, out);
    out.extend_from_slice(&line[i..]);
}

/// strip a blockquote marker (up to 3 spaces + '>' + one optional space),
/// expanding leading tabs relative to the content column
/// where `inner` sits inside `outer`, if it does
pub(crate) fn offset_in(outer: &[u8], inner: &[u8]) -> Option<usize> {
    let (o, i) = (outer.as_ptr() as usize, inner.as_ptr() as usize);
    (i >= o && i + inner.len() <= o + outer.len()).then(|| i - o)
}

/// the text of a quote line past its prefix, appended to `out`. returns where that text starts in
/// `line` and how many bytes the re-indent of a tab put in front of it
pub(crate) fn bq_strip(line: &[u8], indent: usize, base: usize, out: &mut Vec<u8>) -> (usize, usize) {
    let (b1, _) = dedent(line, 0, indent + 1); // through the '>'
    // content column if one space follows '>'
    let before = out.len();
    let i = norm_ws(line, b1, indent + 1, indent + 2, base, out);
    let added = out.len() - before;
    out.extend_from_slice(&line[i..]);
    (i, added)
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

pub(crate) fn byte_run_digits(s: &[u8]) -> usize {
    let mut i = 0;
    while i < s.len() && s[i].is_ascii_digit() {
        i += 1;
    }
    i
}

/// byte index of the first non-whitespace character
pub(crate) fn ws_end(line: &[u8]) -> usize {
    let mut i = 0;
    while i < line.len() && matches!(line[i], b' ' | b'\t' | b'\r') {
        i += 1;
        if i == SPACE_RUN {
            i = inline::simd_find_not(line, i, *b" ");
        }
    }
    i
}

pub(crate) fn skip_blank_lines(content: &[u8], mut i: usize) -> usize {
    // a line is blank when nothing but whitespace comes before its newline, so look only as far as
    // the first byte that is not whitespace: measuring every line first costs the length of a long
    // line at every nesting level
    while i < content.len() {
        let j = i + ws_end(&content[i..]);
        if j < content.len() && content[j] != b'\n' {
            break;
        }
        i = if j < content.len() { j + 1 } else { j };
    }
    i
}


pub(crate) trait ParseU32 {
    fn parse_u32_lossy(&self) -> Option<u32>;
}

impl ParseU32 for [u8] {
    fn parse_u32_lossy(&self) -> Option<u32> {
        let mut v: u32 = 0;
        for &b in self {
            v = v.checked_mul(10)?.checked_add((b - b'0') as u32)?;
        }
        Some(v)
    }
}

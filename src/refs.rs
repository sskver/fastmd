//! link reference definitions: `[label]: destination "title"`.
//! A pre-pass collects the map (references may be forward), then blocks()
//! consumes definition lines so they don't render as paragraphs.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::rc::Rc;


#[derive(Clone)]
pub(crate) struct Def {
    pub dest: Vec<u8>,
    pub title: Option<Vec<u8>>,
}

/// fx-style multiply-rotate hasher: label lookups happen for every `]`,
/// and SipHash's per-byte cost shows up in profiles
#[derive(Default)]
pub(crate) struct FxHasher {
    hash: u64,
}

const FXK: u64 = 0x51_7c_c1_b7_27_22_0a_95;

#[inline]
fn fxmix(h: u64, w: u64) -> u64 {
    (h.rotate_left(5) ^ w).wrapping_mul(FXK)
}

impl Hasher for FxHasher {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        let mut h = self.hash;
        let (chunks, rem) = bytes.as_chunks::<8>();
        for chunk in chunks {
            h = fxmix(h, u64::from_le_bytes(*chunk));
        }
        let mut last = 0u64;
        for &b in rem {
            last = (last << 8) | b as u64;
        }
        self.hash = fxmix(h, last);
    }
    #[inline]
    fn write_u8(&mut self, i: u8) {
        self.hash = fxmix(self.hash, i as u64);
    }
    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.hash = fxmix(self.hash, i as u64);
    }
    #[inline]
    fn finish(&self) -> u64 {
        self.hash
    }
}

pub(crate) type Map = HashMap<Vec<u8>, Rc<Def>, BuildHasherDefault<FxHasher>>;

/// normalize a label: Unicode-case-folded, whitespace runs collapsed to
/// one space
pub(crate) fn normalize_into<'a>(label: &[u8], out: &'a mut Vec<u8>) -> &'a [u8] {
    out.clear();
    let mut in_ws = false;
    let s = if label.is_ascii() {
        // overwhelmingly common case: plain ASCII, byte lowering suffices
        None
    } else {
        std::str::from_utf8(label).ok()
    };
    let s = match s {
        None => {
            for &b in label {
                if b == b' ' || b == b'\t' || b == b'\n' || b == b'\r' {
                    in_ws = true;
                    continue;
                }
                if in_ws && !out.is_empty() {
                    out.push(b' ');
                }
                in_ws = false;
                out.push(b.to_ascii_lowercase());
            }
            while out.last() == Some(&b' ') {
                out.pop();
            }
            return out;
        }
        Some(s) => s,
    };
    for ch in s.chars() {
        if ch.is_whitespace() {
            in_ws = true;
            continue;
        }
        if in_ws && !out.is_empty() {
            out.push(b' ');
        }
        in_ws = false;
        for lo in ch.to_lowercase() {
            if lo == '\u{df}' {
                // full case folding: both ß and ẞ match SS
                out.extend_from_slice(b"ss");
            } else {
                let mut tmp = [0u8; 4];
                out.extend_from_slice(lo.encode_utf8(&mut tmp).as_bytes());
            }
        }
    }
    while out.last() == Some(&b' ') {
        out.pop();
    }
    out
}

pub(crate) fn normalize(label: &[u8]) -> Vec<u8> {
    let mut buf = Vec::new();
    normalize_into(label, &mut buf).to_vec()
}

/// parse a full definition at a line boundary `start`; (raw label, def, index past it)
pub(crate) fn parse_def_at(src: &[u8], start: usize) -> Option<(Vec<u8>, Def, usize)> {
    let n = src.len();
    let mut i = start;
    let mut ind = 0usize;
    while i < n && src[i] == b' ' && ind < 4 {
        i += 1;
        ind += 1;
    }
    if ind >= 4 || src.get(i) != Some(&b'[') {
        return None;
    }
    i += 1;
    let lstart = i;
    // label: no unescaped '[' or ']', no blank lines, may span lines
    let mut lend = usize::MAX;
    while i < n {
        match src[i] {
            b'[' => return None,
            b'\\' if i + 1 < n && src[i + 1] != b'\n' => i += 2,
            b']' => {
                lend = i;
                break;
            }
            b'\n' => {
                let mut j = i + 1;
                while j < n && (src[j] == b' ' || src[j] == b'\t' || src[j] == b'\r') {
                    j += 1;
                }
                if j >= n || src[j] == b'\n' {
                    return None; // blank line inside the label
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    // cmark's limit: a label of more than 1000 bytes is not a label, so this is no definition
    if lend == usize::MAX || lend == lstart || lend - lstart > crate::inline::MAX_LABEL {
        return None;
    }
    let label = src[lstart..lend].to_vec();
    if label.iter().all(|&b| b.is_ascii_whitespace()) {
        return None; // blank label
    }
    i = lend + 1;
    if src.get(i) != Some(&b':') {
        return None;
    }
    i += 1;
    // whitespace after the colon, possibly one line break (no blank lines)
    i = skip_ws_line(src, i)?;
    let dest = parse_dest(&src[i..])?;
    let dend = i + dest.len();
    let le = super::line_end(src, dend);
    let mut end = if le < n { le + 1 } else { le };
    // title: same line after spaces, or the next line (no blank between)
    let mut k = dend;
    while k < le && (src[k] == b' ' || src[k] == b'\t') {
        k += 1;
    }
    let mut title = None;
    if k < le {
        // the title must be separated from the destination by whitespace
        if k == dend {
            return None;
        }
        // must be a title, else the definition is invalid (trailing junk)
        let (t, te) = parse_title_at(src, k)?;
        let tel = super::line_end(src, te);
        if !src[te..tel].iter().all(|&b| b == b' ' || b == b'\t' || b == b'\r') {
            return None;
        }
        title = Some(t);
        end = if tel < n { tel + 1 } else { tel };
    } else if end < n {
        let mut m = end;
        while m < n && (src[m] == b' ' || src[m] == b'\t' || src[m] == b'\r') {
            m += 1;
        }
        if m < n && src[m] != b'\n' {
            if let Some((t, te)) = parse_title_at(src, m) {
                let tel = super::line_end(src, te);
                if src[te..tel].iter().all(|&b| b == b' ' || b == b'\t' || b == b'\r') {
                    title = Some(t);
                    end = if tel < n { tel + 1 } else { tel };
                }
            }
        }
    }
    let mut out = Vec::with_capacity(dest.len());
    clean_dest_into(dest, &mut out);
    let title = title.map(|t| {
        let mut tv = Vec::with_capacity(t.len());
        unescape_into(&t, &mut tv);
        tv
    });
    Some((label, Def { dest: out, title }, end))
}

/// skip spaces/tabs, crossing at most one newline; None if that lands on a
/// blank line
fn skip_ws_line(src: &[u8], mut i: usize) -> Option<usize> {
    let n = src.len();
    while i < n && (src[i] == b' ' || src[i] == b'\t' || src[i] == b'\r') {
        i += 1;
    }
    if i < n && src[i] == b'\n' {
        i += 1;
        while i < n && (src[i] == b' ' || src[i] == b'\t' || src[i] == b'\r') {
            i += 1;
        }
        if i >= n || src[i] == b'\n' {
            return None; // blank line: the definition ends here
        }
    }
    if i >= n {
        return None;
    }
    Some(i)
}

/// a quoted title at `k`, possibly spanning lines; (inner bytes, past the quote)
fn parse_title_at(src: &[u8], k: usize) -> Option<(Vec<u8>, usize)> {
    let n = src.len();
    let close = match *src.get(k)? {
        b'"' => b'"',
        b'\'' => b'\'',
        b'(' => b')',
        _ => return None,
    };
    let mut i = k + 1;
    let istart = i;
    let parens = close == b')';
    while i < n {
        match src[i] {
            b'\\' if i + 1 < n => i += 2,
            // a parenthesized title may not contain unescaped parens
            b'(' if parens => return None,
            b if b == close => return Some((src[istart..i].to_vec(), i + 1)),
            b'\n' => {
                let mut j = i + 1;
                while j < n && (src[j] == b' ' || src[j] == b'\t' || src[j] == b'\r') {
                    j += 1;
                }
                if j >= n || src[j] == b'\n' {
                    return None; // blank line inside a title
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    None
}

pub(crate) fn parse_dest(s: &[u8]) -> Option<&[u8]> {
    if s.is_empty() {
        return None;
    }
    if s[0] == b'<' {
        // <...>: backslash escapes allowed; spaces allowed; raw < > and
        // newlines not
        let mut i = 1;
        while i < s.len() {
            match s[i] {
                b'\\' if i + 1 < s.len() => i += 2,
                b'>' => return Some(&s[..i + 1]),
                b'<' | b'\n' | b'\r' => return None,
                _ => i += 1,
            }
        }
        None
    } else {
        // non-bracketed: stops at ASCII whitespace or unbalanced ')';
        // parens must balance; backslash escapes allowed
        let mut depth = 0usize;
        let mut i = 0;
        while i < s.len() {
            // skip to the next byte that matters, the rest are destination
            i = super::inline::simd_find(s, i, *b"\\() \t\n\r");
            if i >= s.len() {
                break;
            }
            match s[i] {
                b'\\' if i + 1 < s.len() && super::inline::is_ascii_punct(s[i + 1]) => i += 2,
                b'(' => {
                    depth += 1;
                    // cmark gives up once the destination nests more than 32
                    // unbalanced `(`. without the bound a link tail whose
                    // parens never balance walks the whole rest of the span
                    // per candidate, which is quadratic on "(](u)[x]" * n
                    if depth > 32 {
                        return None;
                    }
                    i += 1;
                }
                b')' => {
                    if depth == 0 {
                        break;
                    }
                    depth -= 1;
                    i += 1;
                }
                b' ' | b'\t' | b'\n' | b'\r' => break,
                _ => i += 1,
            }
        }
        if i == 0 || depth != 0 {
            return None;
        }
        Some(&s[..i])
    }
}

/// strip backslash escapes (a backslash before ASCII punctuation is
/// removed), writing into `out`
pub(crate) fn unescape_into(s: &[u8], out: &mut Vec<u8>) {
    // the bytes up to each backslash go over whole
    let mut i = 0;
    loop {
        let j = super::inline::simd_find(s, i, [b'\\'; 1]);
        out.extend_from_slice(&s[i..j]);
        if j >= s.len() {
            return;
        }
        // a backslash before ASCII punctuation is dropped, the byte after it
        // kept as it is (even when it is another backslash)
        if j + 1 < s.len() && super::inline::is_ascii_punct(s[j + 1]) {
            out.push(s[j + 1]);
            i = j + 2;
        } else {
            out.push(b'\\');
            i = j + 1;
        }
    }
}

/// strip angle brackets and process backslash escapes, writing into `out`
pub(crate) fn clean_dest_into(dest: &[u8], out: &mut Vec<u8>) {
    let inner = if dest.first() == Some(&b'<') && dest.last() == Some(&b'>') && dest.len() >= 2 {
        &dest[1..dest.len() - 1]
    } else {
        dest
    };
    unescape_into(inner, out);
}

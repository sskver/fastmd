//! link reference definitions: `[label]: destination "title"`.
//! A pre-pass collects the map (references may be forward), then blocks()
//! consumes definition lines so they don't render as paragraphs.
//! Definitions may span lines: the destination can sit on the line after
//! the label, and the title may start on either line and wrap further.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::rc::Rc;

use super::html;

#[derive(Clone)]
pub(crate) struct Def {
    pub dest: Vec<u8>,
    pub title: Option<Vec<u8>>,
}

/// fx-style multiply-rotate hasher: label lookups happen for every `]`
/// in the text, and SipHash's per-byte cost shows up in profiles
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

/// the visual column of byte index `i` within `line`: every tab before it
/// advances to the next four-column stop, so a marker strip that counted bytes
/// can be compared against a container column
fn col_at(line: &[u8], i: usize) -> usize {
    let mut col = 0;
    for &b in &line[..i.min(line.len())] {
        col = match b {
            b'\t' => (col / 4 + 1) * 4,
            b'\r' => col,
            _ => col + 1,
        };
    }
    col
}

/// byte index just past a line's blockquote prefixes and the spaces that
/// follow them: where its content starts once the containers it sits in are
/// stripped. the scan compares this against the column an open fence or html
/// block was opened at, so a prefixed line stays inside a block of its own
/// container while an unmarked line leaves it
fn quote_prefix_end(line: &[u8], k0: usize) -> usize {
    let mut off = k0;
    let mut rest = &line[k0..];
    while rest.first() == Some(&b'>') {
        let step = if rest.get(1) == Some(&b' ') || rest.get(1) == Some(&b'\t') {
            2
        } else {
            1
        };
        rest = &rest[step..];
        off += step;
        let w = super::ws_end(rest);
        rest = &rest[w..];
        off += w;
    }
    off
}

/// pre-pass: collect all definitions in document order (first wins),
/// skipping fenced code blocks, HTML blocks (so a def-looking line inside
/// a `<div>`, a comment or a CDATA section is not a definition) and
/// paragraph continuation lines.
pub(crate) fn scan(src: &[u8]) -> Map {
    let mut map = Map::default();
    let n = src.len();
    let mut pos = 0;
    // an open fence or html block, with the container content column it was
    // opened at: a non-blank line outdented past that column is back at the
    // enclosing level and escapes the block (see the check in the loop)
    let mut fence: Option<(u8, usize, usize)> = None;
    let mut html: Option<(html::BlockEnd, usize)> = None;
    let mut in_paragraph = false;
    // how deep the previous line sat inside blockquotes: a line that goes
    // deeper opens a container whose content starts a fresh block, while a
    // line at the same depth or shallower continues what is already open
    let mut prev_q = 0usize;
    // content column of the innermost container the scan has seen: 0 at the
    // root, the column after a list marker or `>` inside one
    let mut col = 0usize;
    // true when `col` came from blockquote markers alone: a blockquote needs
    // its `>` on every line but a lazy paragraph line, so a blank line closes
    // it, and an unmarked line is never its content (R7-1)
    let mut col_q = false;
    while pos < n {
        let le = super::line_end(src, pos);
        let line = &src[pos..le];
        let after = if le < n { le + 1 } else { le };
        let (ind, k0) = super::lead(line);
        // a non-blank line outdented past the column a block was opened at is
        // back at the enclosing level: only a *paragraph* pulls a lazy line
        // down into a container, so an unmarked line after `> ``` ` or
        // `> <!--` is top-level content again and may well be a definition.
        // cmark agrees (`[d]\n> ```\n[d]: /u` and `[d]\n><![CDATA[\n[d]:-`
        // both resolve d), where the scan kept the block open over the line
        // and hid it (R5-1). the line's own level is measured with its
        // blockquote prefixes off, so `> [foo]: /z` under `> ``` ` stays
        // inside the fence that `> ``` ` opened
        if k0 < line.len() && (fence.is_some() || html.is_some()) {
            // the prefix walk only matters while a block is actually open,
            // which is the minority of lines in a real document
            let lvl = ind + (quote_prefix_end(line, k0) - k0);
            if fence.is_some_and(|(_, _, c)| lvl < c) {
                fence = None;
            }
            if html.as_ref().is_some_and(|t| lvl < t.1) {
                html = None;
            }
        }
        if let Some((fc, flen, _)) = fence {
            let t = line.trim_ascii();
            if t.len() >= flen && t[0] == fc && t.iter().all(|&b| b == fc) {
                fence = None;
            }
            pos = after;
            continue;
        }
        if let Some((end, c)) = html.take() {
            if !html::block_end_hit(&end, line) {
                html = Some((end, c));
            }
            in_paragraph = false;
            pos = after;
            continue;
        }
        if k0 >= line.len() && col_q {
            col = 0;
            col_q = false;
        }
        let mut rest = &line[k0..];
        // the container column *before* this line gets a chance to move it:
        // the definition gate below needs to know whether this line is inside
        // that container or out of it
        let was_col = col;
        if k0 < line.len() && ind < col && !in_paragraph {
            // this line is outdented past the container and starts a block
            // of its own, so it belongs to an enclosing one: its column is
            // the nearest guess we have. a line that merely continues an
            // open paragraph does not leave the container (a lazy line
            // cannot start a block), so it must not move `col`, or the
            // properly indented marker line under it reads as lazy too. a
            // blank line does not move it either: a blank under an open item
            // leaves the item open, and the definition at the end of one
            // (`- a`, blank, `    [d]: /u`) is still item content (R5-1).
            // the next real line outdents itself if it has left
            col = ind;
        }
        if ind < 4 {
            // a line that reaches here carries no container marker, so the
            // block it opens sits at the root: nothing but its own terminator
            // ends it, hence the open column 0
            if rest.len() >= 3 && (rest[0] == b'`' || rest[0] == b'~') {
                let r = super::byte_run(rest, rest[0]);
                if r >= 3 {
                    fence = Some((rest[0], r, 0));
                    in_paragraph = false;
                    pos = after;
                    continue;
                }
            }
            if rest.first() == Some(&b'<') {
                if let Some(end) = html::html_block_opens(rest) {
                    // the terminator may sit on the opening line itself:
                    // `<!-- links -->` is a complete html block, and the
                    // definitions under it are definitions. keeping the
                    // block open swallowed every one of them, which is the
                    // README pattern `See [docs].` + `<!-- links -->` +
                    // `[docs]: /u` (R5-1, missed since round 2)
                    if !html::block_end_hit(&end, line) {
                        html = Some((end, 0));
                    }
                    in_paragraph = false;
                    pos = after;
                    continue;
                }
            }
        }
        // a line indented four past the *container it sits in* cannot
        // interrupt an open paragraph (spec: an indented code block cannot
        // interrupt a paragraph): it is a lazy continuation line, and its
        // `>` or `-` is text rather than a marker. the indent is measured
        // against `col`, the content column of the innermost container the
        // previous marker line opened, because four spaces inside a list
        // item whose content starts at column 2 is still item content
        if in_paragraph && k0 < line.len() && ind >= col + 4 {
            // (a whitespace-only line is not a continuation: it ends the
            // paragraph, which is what the state at the bottom says)
            pos = after;
            continue;
        }
        // under a blockquote's open paragraph an unmarked line four columns in
        // is a lazy line (an indented code block cannot interrupt a
        // paragraph) whatever its text looks like (R7-3)
        if in_paragraph && k0 < line.len() && col_q && ind >= 4 && rest[0] != b'>' {
            pos = after;
            continue;
        }
        // a (possibly multi-line) definition. four past the *container* the
        // line sits in is indented code, not a definition, so the gate is that
        // container's content column plus four - at the root the same four
        // spaces it always was. a line outdented past the container is not
        // container content at all: it is a lazy paragraph line or a block of
        // an enclosing level, and for it the root rule still applies (R5-1:
        // `- a`, blank, `    [d]: /u` is a definition two columns into the
        // item, while `> 1. > a` + `\t[d]: /u` is a lazy line and cmark keeps
        // it text). the parse starts at the line's first non-blank byte,
        // because the container's own indent is not part of the definition
        let def_ind = if ind >= was_col {
            was_col + 4
        } else {
            4
        };
        if ind < def_ind && rest.first() == Some(&b'[') && !in_paragraph {
            if let Some((label, def, end)) = parse_def_at(src, pos + k0) {
                map.entry(normalize(&label)).or_insert(Rc::new(def));
                pos = end;
                continue;
            }
        }
        // strip blockquote markers so defs inside containers are still
        // collected. `cind` is the indent of the content once the prefixes
        // are off: four spaces there is a code block inside the container,
        // which ends any paragraph
        let mut stripped = false;
        let mut q = 0usize;
        let mut cind = 0usize;
        // the column the content starts at, so the container's content
        // column can be recorded from it
        let mut off = k0;
        while rest.first() == Some(&b'>') {
            let step = if rest.get(1) == Some(&b' ') || rest.get(1) == Some(&b'\t') {
                2
            } else {
                1
            };
            rest = &rest[step..];
            off += step;
            cind = super::ws_end(rest);
            rest = &rest[cind..];
            off += cind;
            q += 1;
            stripped = true;
        }
        // the same content with list markers off as well. only the
        // paragraph state at the bottom uses this: `- a` opens the item's
        // content paragraph, so the line under it continues that paragraph
        // instead of starting a definition (R4-4). the block detection
        // stays on `rest`, because a line that carries no container prefix
        // escapes a container's html block or fence, so treating a list
        // marker as a container level there makes the scan swallow lines
        // that are really top-level definitions
        let (mut inner, mut iind) = (rest, cind);
        let mut lstripped = false;
        // the column `inner` starts at. the quote loop above counted bytes,
        // which is the same thing until a tab turns up, and a list marker's
        // content offset is a byte count too: `- \t  x` is five bytes of
        // separator but six columns. `item_col` is the block stage's own
        // answer, and the scan needs the same one to tell an item's definition
        // from indented code inside the item
        let mut icol = ind + (off - k0);
        while iind < 4 && !inner.is_empty() {
            match super::list_marker(inner) {
                Some((_, mlen, coff, _)) => {
                    let (mrest, mcol) = (inner, icol);
                    let nxt = &inner[coff.min(inner.len())..];
                    iind = super::ws_end(nxt);
                    inner = &nxt[iind..];
                    icol = super::item_col(mcol, 0, mrest, mlen, coff);
                    lstripped = true;
                }
                None => break,
            }
        }
        // this line opens a container (a deeper quote, or a list item), so
        // what follows its markers starts a fresh block: a definition there
        // is a definition even where a paragraph was open outside, and a
        // definition line leaves no paragraph behind it
        // a marker that cannot interrupt a paragraph (an ordered one that does
        // not start at 1, or an empty item) is plain text of the open
        // paragraph: `[x]`, `a`, `2) [x]: /u` is one paragraph (R7-3)
        if in_paragraph && lstripped && q <= prev_q {
            if let Some((true, _, coff, _)) = super::list_marker(rest) {
                let d = super::byte_run_digits(rest);
                let num = rest[..d].iter().fold(0u32, |a, &b| a.saturating_mul(10).saturating_add((b - b'0') as u32));
                let empty = rest[coff.min(rest.len())..].iter().all(|b| b.is_ascii_whitespace());
                if num != 1 || empty {
                    pos = after;
                    continue;
                }
            } else if let Some((false, _, coff, _)) = super::list_marker(rest) {
                if rest[coff.min(rest.len())..].iter().all(|b| b.is_ascii_whitespace()) {
                    pos = after;
                    continue;
                }
            }
        }
        let fresh = q > prev_q || lstripped;
        if fresh {
            in_paragraph = false;
            // the content column the lines under this one belong to - but only
            // if this line has content. an empty container line (`> ` or `1. `
            // with nothing after the marker) opens nothing: there is no
            // paragraph for a later unmarked line to be lazy about, so that
            // line is at the root, and taking the column from the empty marker
            // made indented code four columns in read as item content
            if !inner.is_empty() {
                col = icol;
                col_q = q > 0 && !lstripped;
            } else if q > 0 && !lstripped {
                // an empty `>` line opens a quote with no paragraph in it, and
                // an unmarked line after it is back at the root (R7-1)
                col = 0;
                col_q = false;
            }
        }
        prev_q = q;
        // fences and html blocks inside containers hide definitions too. a
        // blockquote prefix leaves the content in `rest`, a list marker one
        // level deeper leaves it in `inner`, so `- <!--` opens a comment whose
        // lines are not definitions (R5-1). the escape check at the top of the
        // loop is what makes this safe for the other direction: a line with no
        // marker at all is outdented past the block and back out of it, so a
        // top-level definition under an item's open block is still collected
        let btext = if stripped {
            rest
        } else if lstripped {
            inner
        } else {
            &b""[..]
        };
        if !btext.is_empty() {
            if btext.len() >= 3 && (btext[0] == b'`' || btext[0] == b'~') {
                let r = super::byte_run(btext, btext[0]);
                if r >= 3 {
                    fence = Some((btext[0], r, col));
                    in_paragraph = false;
                    pos = after;
                    continue;
                }
            }
            if btext.first() == Some(&b'<') {
                if let Some(end) = html::html_block_opens(btext) {
                    if !html::block_end_hit(&end, line) {
                        html = Some((end, col));
                    }
                    // an html block interrupts the paragraph above it, in a
                    // container as much as at the top level
                    in_paragraph = false;
                    pos = after;
                    continue;
                }
            }
        }
        // the text a definition is collected from: the line with its
        // blockquote prefixes off, or with the list markers off as well when
        // this line opened the item. `- [d]: /u` is a definition *and* an
        // empty item, so the reference above it resolves (R6-5); round 3 made
        // blocks() consume such a definition and the scan never collected it,
        // which is why the forward reference stayed text
        let in_item = rest.first() != Some(&b'[') && lstripped && inner.first() == Some(&b'[');
        let defsrc = if in_item { inner } else { rest };
        // the same indent gate as the top-level path: the line has to be
        // content of its container rather than four columns past it, or the
        // definition is really indented code (`\t1. [d]: /u` under an open
        // paragraph at the root is a code block, not an item holding a
        // definition)
        if !defsrc.is_empty()
            && defsrc[0] == b'['
            && !in_paragraph
            && (ind < 4 || stripped || (in_item && ind < def_ind))
        {
            // an item's definition may wrap onto the next line the same way a
            // top-level one does (`- [d]:` + `  /u`), so the list case goes
            // through the whole-form parser rather than the single-line one
            if in_item {
                let at = inner.as_ptr() as usize - src.as_ptr() as usize;
                // the item's content column is counted in bytes by the marker
                // strip above, which is only the same as the column when no
                // tab is involved: `- ` + tab + two spaces puts the content
                // four columns past the item, where it is indented code and
                // not a definition (cmark agrees)
                if col_at(line, at - pos) < col + 4 {
                    if let Some((label, def, end)) = parse_def_at(src, at).filter(|d| cont_ok(src, at, d.2)) {
                        map.entry(normalize(&label)).or_insert(Rc::new(def));
                        pos = end;
                        continue;
                    }
                }
            } else if let Some((label, mut def)) = parse_def(defsrc) {
                // title may live on the following line
                if def.title.is_none() && after < n {
                    let le2 = super::line_end(src, after);
                    let l2 = &src[after..le2];
                    if super::vis_indent(l2) < 4 {
                        if let Some(t) = parse_title_only(&l2[super::ws_end(l2)..]) {
                            let mut tv = Vec::with_capacity(t.len());
                            unescape_into(&t, &mut tv);
                            def.title = Some(tv);
                            map.entry(normalize(&label)).or_insert(Rc::new(def));
                            pos = if le2 < n { le2 + 1 } else { le2 };
                            continue;
                        }
                    }
                }
                map.entry(normalize(&label)).or_insert(Rc::new(def));
                pos = after;
                continue;
            }
        }
        // track paragraph state: a non-blank line that doesn't start a block
        // continues a paragraph, and definitions can't interrupt one. the
        // first byte filters out ordinary prose lines before the full test
        let blockish = matches!(
            inner.first(),
            Some(b'#') | Some(b'>') | Some(b'`') | Some(b'~') | Some(b'<')
                | Some(b'-') | Some(b'*') | Some(b'+') | Some(b'_') | Some(b'0'..=b'9')
        );
        // a marker with no content of its own (`>` alone, `-` alone) ends
        // the paragraph inside it, exactly like a blank line, and so does
        // four spaces of indent: that content is a code block
        let def_here = inner.first() == Some(&b'[') && parse_def(inner).is_some();
        in_paragraph = !(k0 >= line.len()
            || inner.is_empty()
            || iind >= 4
            || (blockish && super::starts_block(inner))
            || (fresh && def_here));
        pos = after;
    }
    map
}

/// a definition that wraps onto later lines keeps them in its paragraph, so
/// none of them may start a block of its own: `- [x]:` over `-` is two items
/// and `[x]:` over `#` a paragraph and a heading (R7-3)
fn cont_ok(src: &[u8], at: usize, end: usize) -> bool {
    let mut p = super::line_end(src, at) + 1;
    while p < end.min(src.len()) {
        let le = super::line_end(src, p);
        let l = &src[p..le];
        if super::starts_block(&l[super::ws_end(l)..]) {
            return false;
        }
        p = le + 1;
    }
    true
}

/// parse a full definition starting at a line boundary `start` in `src`;
/// returns (raw label, def, byte index just past the definition)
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
    if lend == usize::MAX || lend == lstart {
        return None;
    }
    let label = src[lstart..lend].to_vec();
    if label.iter().all(|&b| b.is_ascii_whitespace()) {
        return None; // blank label
    }
    i = lend + 1;
    while i < n && (src[i] == b' ' || src[i] == b'\t') {
        i += 1;
    }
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

/// skip spaces/tabs; if at a line end, cross exactly one newline and skip
/// the next line's leading spaces; None if that lands on a blank line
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

/// a quoted title at `k` in `src`, possibly spanning lines (no blank
/// lines); returns (inner bytes, index just past the closing quote)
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

/// parse `[label]: dest "title"` from block-start `rest` (single line,
/// used for definitions inside containers whose lines were pre-stripped)
pub(crate) fn parse_def(rest: &[u8]) -> Option<(Vec<u8>, Def)> {
    let n = rest.len();
    if rest[0] != b'[' {
        return None;
    }
    // label: up to first unescaped ']', must be non-blank
    let mut j = 1;
    let mut label_end = None;
    while j < n {
        match rest[j] {
            b'\\' => j += 2,
            b']' => {
                label_end = Some(j);
                break;
            }
            b'[' => return None, // no nested brackets in labels
            _ => j += 1,
        }
    }
    let le = label_end?;
    if le == 1 || rest[1..le].iter().all(|&b| b == b' ' || b == b'\t') {
        return None; // empty label
    }
    if rest.get(le + 1) != Some(&b':') {
        return None;
    }
    j = le + 2;
    while j < n && (rest[j] == b' ' || rest[j] == b'\t') {
        j += 1;
    }
    let dest = parse_dest(&rest[j..])?;
    j += dest.len();
    let mut title = None;
    if j < n {
        let mut k = j;
        while k < n && (rest[k] == b' ' || rest[k] == b'\t') {
            k += 1;
        }
        if k > j {
            // trailing junk after the destination invalidates the definition
            title = Some(parse_title_only(&rest[k..])?);
        } else if j < n {
            return None;
        }
    }
    let title = title.map(|t| {
        let mut tv = Vec::with_capacity(t.len());
        unescape_into(&t, &mut tv);
        tv
    });
    Some((rest[1..le].to_vec(), Def { dest: clean_dest(dest), title }))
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
            match s[i] {
                b'\\' if i + 1 < s.len() && super::inline::is_ascii_punct(s[i + 1]) => i += 2,
                b'(' => {
                    depth += 1;
                    // cmark gives up once the destination nests more than
                    // 32 unbalanced `(` (manual_scan_link_url_2's nb_p
                    // bound). without it a link tail in text whose parens
                    // never balance walks the whole rest of the span per
                    // candidate, which is quadratic on "(](u)[x]" * n:
                    // 1.37s against cmark's 20ms (R5-2)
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

/// a line that is only a title string: `"..."`, `'...'`, `(...)`
pub(crate) fn parse_title_only(s: &[u8]) -> Option<Vec<u8>> {
    let s = s.trim_ascii_end();
    if s.len() < 2 {
        return None;
    }
    let (open, close) = match s[0] {
        b'"' => (b'"', b'"'),
        b'\'' => (b'\'', b'\''),
        b'(' => (b'(', b')'),
        _ => return None,
    };
    if s[s.len() - 1] != close {
        return None;
    }
    let inner = &s[1..s.len() - 1];
    if inner.contains(&open) {
        return None;
    }
    Some(inner.to_vec())
}

/// strip backslash escapes (a backslash before ASCII punctuation is
/// removed), writing into `out`
pub(crate) fn unescape_into(s: &[u8], out: &mut Vec<u8>) {
    // the input-escaping pairs fold back first: a destination containing
    // a literal \x01/\x02 arrives as \x01\x02 / \x01\x03 (the whole
    // document was escaped), and percent-encoding must see the original
    // byte so `[a](<\x01b>)` yields %01, never %01%02. a \x01\x00 pair is
    // a lazy-continuation marker on a definition line: it is not content
    let mut i = 0;
    while i < s.len() {
        if s[i] == 1 && i + 1 < s.len() && matches!(s[i + 1], 0 | 2 | 3) {
            if s[i + 1] != 0 {
                out.push(if s[i + 1] == 2 { 1 } else { 2 });
            }
            i += 2;
            continue;
        }
        if s[i] == b'\\' && i + 1 < s.len() && super::inline::is_ascii_punct(s[i + 1]) {
            i += 1;
        }
        out.push(s[i]);
        i += 1;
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

pub(crate) fn clean_dest(dest: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(dest.len());
    clean_dest_into(dest, &mut out);
    out
}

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

/// For a line's content (indent stripped): (ordered, marker width, content
/// indent relative to the line). cmark's tab rule: spaces after the marker
/// count fully (up to 4); a tab, or more than 4 spaces, leaves the excess
/// as indentation inside the item.
pub(crate) fn list_marker(rest: &[u8]) -> Option<(bool, usize, usize, u8)> {
    let c = rest[0];
    let (ordered, w, delim) = if c == b'-' || c == b'*' || c == b'+' {
        if is_thematic(rest) {
            return None;
        }
        (false, 1, c)
    } else if c.is_ascii_digit() {
        let d = byte_run_digits(rest);
        if d > 0 && d <= 9 && rest.len() > d && (rest[d] == b'.' || rest[d] == b')') {
            (true, d + 1, rest[d])
        } else {
            return None;
        }
    } else {
        return None;
    };
    // marker must be followed by space, tab, or end of line
    let mut i = w;
    let mut ns = 0;
    while i < rest.len() && rest[i] == b' ' {
        i += 1;
        ns += 1;
    }
    if ns == 0 {
        if i < rest.len() && rest[i] != b'\t' {
            return None;
        }
        return Some((ordered, w, w + 1, delim)); // tab or empty item
    }
    if ns >= 5 || rest[w + ns..].iter().all(|&b| b == b' ' || b == b'\t' || b == b'\r') {
        // excess spaces -> code inside item; a line blank after the marker
        // means the content indent is just one past the marker
        return Some((ordered, w, w + 1, delim));
    }
    Some((ordered, w, w + ns, delim))
}

/// the visual column an item's content starts at. `list_marker`'s content
/// offset is a *byte* count and the two part company when the separator is a
/// tab: `-\t` is two bytes but the tab advances to column 4, so passing the
/// byte count as the column re-indents the item's first line and every block
/// in it renders two spaces deeper than cmark. the caller passes its own
/// `list_marker` width and offset: re-parsing here cost 1% on the spec corpus
pub(crate) fn item_col(markcol: usize, base: usize, rest: &[u8], w: usize, content_off: usize) -> usize {
    // the separator run, walked once and stopping at the first content byte:
    // scanning the whole line per marker is quadratic on a line that packs its
    // markers hundreds deep
    let mut i = w;
    // tab stops are absolute: `base` is the column the buffer starts at
    let mut col = base + markcol + w;
    let mut tabs = false;
    while i < rest.len() && matches!(rest[i], b' ' | b'\t' | b'\r') {
        if rest[i] == b'\t' {
            col = (col / 4 + 1) * 4;
            tabs = true;
        } else if rest[i] != b'\r' {
            col += 1;
        }
        i += 1;
    }
    // an empty item, and a separator with no tab in it, both take the column
    // list_marker already worked out (its content offset is the column when
    // only spaces are involved)
    if i >= rest.len() || !tabs {
        return markcol + content_off;
    }
    // more than four columns past the marker is not separation but content,
    // and the content column is then one past the marker - the same rule
    // list_marker applies to a run of five or more spaces (spec example 7:
    // `-\t\tfoo` is an item holding indented code, not an item at column 8)
    if col - (base + markcol + w) > 4 {
        markcol + w + 1
    } else {
        col - base
    }
}

/// given starts_block(rest) is true: may this block interrupt a paragraph?
/// empty list items never can; ordered lists only with start number 1
pub(crate) fn interrupts_paragraph(rest: &[u8]) -> bool {
    match list_marker(rest) {
        Some((ordered, w, _ci, _d)) => {
            let after = if matches!(rest.get(w), Some(b' ') | Some(b'\t')) { w + 1 } else { w };
            if rest.len() <= after || is_blank(&rest[after..]) {
                return false;
            }
            if ordered {
                let d = byte_run_digits(rest);
                rest[..d].parse_u32_lossy() == Some(1)
            } else {
                true
            }
        }
        None => true,
    }
}

/// after stripping container prefixes (blockquote markers, list markers),
/// does this line leave an open paragraph somewhere inside? lazy
/// continuation applies to the innermost open paragraph, so a line like
/// `> Blockquote` still allows lazy text below it
pub(crate) fn opens_paragraph(line: &[u8], open: bool) -> bool {
    let mut r = line;
    // a container prefix was stripped: the line is no continuation of a paragraph
    // that was open before it
    let mut stripped = false;
    loop {
        if vis_indent(r) >= 4 {
            // indented code, unless it continues a paragraph that was open
            return open && !stripped;
        }
        let t = &r[ws_end(r)..];
        if t.is_empty() {
            return false;
        }
        if t.first() == Some(&b'>') {
            r = if matches!(t.get(1), Some(b' ') | Some(b'\t')) {
                &t[2..]
            } else {
                &t[1..]
            };
            stripped = true;
            continue;
        }
        // cheap container-marker strip: full list_marker() would re-run the
        // thematic scan at every level, turning deeply nested lists quadratic;
        // a thematic line is not a container prefix, so skipping it is safe
        if matches!(t.first(), Some(b'-') | Some(b'*') | Some(b'+'))
            && matches!(t.get(1), Some(b' ') | Some(b'\t') | None)
        {
            r = &t[2.min(t.len())..];
            stripped = true;
            continue;
        }
        if t[0].is_ascii_digit() {
            let d = byte_run_digits(t);
            if d > 0
                && d <= 9
                && matches!(t.get(d), Some(b'.') | Some(b')'))
                && matches!(t.get(d + 1), Some(b' ') | Some(b'\t') | None)
            {
                r = &t[(d + 2).min(t.len())..];
                stripped = true;
                continue;
            }
        }
        // a setext underline turns the open paragraph into a heading, so no
        // paragraph is open after it (unlike every other text line)
        if open && !stripped && matches!(t[0], b'-' | b'=') && is_setext_underline(t) {
            return false;
        }
        // starts_block only knows the paragraph-interrupting html types; a
        // complete type-7 tag on its own line is still a block. with `open`
        // set, that tag cannot interrupt the paragraph above, so this line is
        // more paragraph text and the lazy continuation under it stays valid
        return !t.is_empty()
            && !starts_block(t)
            && (open || !(t[0] == b'<' && html::starts_html_block(t)));
    }
}

/// can this line, read while a paragraph is open, only be that paragraph's
/// text? indented code, an ordered item that does not start at 1, an empty
/// item and a type-7 html tag all start nothing while a paragraph is open
pub(crate) fn cannot_interrupt(indent: usize, rest: &[u8]) -> bool {
    if indent >= 4 {
        return true;
    }
    if let Some((ordered, _, coff, _)) = list_marker(rest) {
        let empty = rest[coff.min(rest.len())..].iter().all(|b| b.is_ascii_whitespace());
        if empty {
            return true;
        }
        if ordered {
            let d = byte_run_digits(rest);
            let num = rest[..d]
                .iter()
                .fold(0u32, |a, &b| a.saturating_mul(10).saturating_add((b - b'0') as u32));
            return num != 1;
        }
        return false;
    }
    rest[0] == b'<' && html::is_type7_start(rest)
}

/// track fenced-code state across item lines: blank lines inside a fence
/// don't end the block and don't make lists loose
pub(crate) fn fence_transition(f: &mut Option<(u8, usize)>, content: &[u8]) {
    // leading whitespace a block at a time (see lines::SPACE_RUN), then whatever else trim_ascii_start takes
    let t = content[ws_end(content)..].trim_ascii_start();
    if let Some((fc, flen)) = *f {
        if t.first() == Some(&fc) {
            let r = byte_run(t, fc);
            if r >= flen && t[r..].trim_ascii().is_empty() {
                *f = None;
            }
        }
    } else if !t.is_empty() && (t[0] == b'`' || t[0] == b'~') {
        let r = byte_run(t, t[0]);
        if r >= 3 {
            let info = t[r..].trim_ascii();
            // a backtick fence's info string may not contain backticks
            if !(t[0] == b'`' && info.contains(&b'`')) {
                *f = Some((t[0], r));
            }
        }
    }
}

/// does `rest` (indent already stripped, < 4) start a block that interrupts a paragraph?
pub(crate) fn starts_block(rest: &[u8]) -> bool {
    match rest.first() {
        None => false,
        Some(b'#') => {
            let h = byte_run(rest, b'#');
            h <= 6 && (rest.len() == h || rest[h] == b' ')
        }
        Some(b'>') => true,
        Some(b'<') => html::is_html_block_start_1_6(rest),
        Some(c @ (b'`' | b'~')) => {
            let run = byte_run(rest, *c);
            // a backtick fence's info string may not contain a backtick, so
            // "``` t`" is paragraph text, not a block start. blocks() and
            // fence_transition() apply that already; this is the same rule
            // from the "could a block start here" side, and without it an item
            // opening with such a line took the block path and went loose
            run >= 3 && (*c == b'~' || !rest[run..].contains(&b'`'))
        }
        Some(b'-' | b'*' | b'+' | b'_') => is_thematic(rest) || list_marker(rest).is_some(),
        Some(b'0'..=b'9') => list_marker(rest).is_some(),
        _ => false,
    }
}

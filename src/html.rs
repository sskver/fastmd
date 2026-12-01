//! raw HTML: block-level HTML blocks and inline raw tags, passed through
//! verbatim (author HTML is trusted; markdown-generated markup is escaped).
//! Start/end conditions follow cmark's scanners:
//!   1: <script|pre|textarea|style + space/>   -> ends on line with </same
//!   2: <!--                                   -> ends on line with -->
//!   3: <?                                     -> ends on line with ?>
//!   4: <! + letter                            -> ends on line with >
//!   5: <![CDATA[                              -> ends on line with ]]>
//!   6: </? blocktagname + space|>|/>          -> ends on blank line
//!   7: complete open/close tag then EOL       -> ends on blank line
//! types 1-6 interrupt paragraphs, 7 does not.

use super::Converter;

const BLOCK_TAGS: [&[u8]; 4] = [b"script", b"pre", b"textarea", b"style"];

const BLOCK_TAG_NAMES: &[&[u8]] = &[
    b"address", b"article", b"aside", b"base", b"basefont", b"blockquote", b"body",
    b"caption", b"center", b"col", b"colgroup", b"dd", b"details", b"dialog", b"dir",
    b"div", b"dl", b"dt", b"fieldset", b"figcaption", b"figure", b"footer", b"form",
    b"frame", b"frameset", b"h1", b"h2", b"h3", b"h4", b"h5", b"h6", b"head",
    b"header", b"hr", b"html", b"iframe", b"legend", b"li", b"link", b"main", b"menu",
    b"menuitem", b"nav", b"noframes", b"ol", b"optgroup", b"option", b"p", b"param",
    b"section", b"search", b"summary", b"table", b"tbody", b"td", b"tfoot", b"th",
    b"thead", b"title", b"tr", b"track", b"ul",
];

/// does this line start a type-7 HTML block: a complete tag with only spaces
/// after it to the end of the line?
pub(crate) fn is_type7_start(rest: &[u8]) -> bool {
    html_block_type(rest, false) == 7
        && matches!(tag_end(rest, 1), Some(e) if rest[e..].iter().all(|&b| b == b' ' || b == b'\t' || b == b'\r'))
}

pub(crate) fn is_html_block_start_1_6(rest: &[u8]) -> bool {
    html_block_type(rest, true) != 0
}

/// cmark's type-1 end condition: a line holding `</` followed by *any* of the
/// four type-1 names, not only the one that opened the block: `<style` is
/// closed by `</pre>`, and `<pre </script>` is a whole type-1 block on its
/// opening line. the spec's "line contains an identical string" is ambiguous
/// between the readings; cmark takes any-of-them, and so do we
pub(crate) fn type1_end_hit(line: &[u8]) -> bool {
    let mut i = 0;
    while i + 2 <= line.len() {
        if line[i] == b'<' && line[i + 1] == b'/' {
            let s = i + 2;
            for tag in BLOCK_TAGS {
                let e = s + tag.len();
                if e <= line.len() && eq_ci(&line[s..e], tag) {
                    return true;
                }
            }
        }
        i += 1;
    }
    false
}

/// does this line open an HTML block of any type? unlike
/// is_html_block_start_1_6 this includes type 7 with its full condition
/// (complete tag, then only spaces to end of line).
fn html_block_opens(rest: &[u8]) -> bool {
    // the tests carry the `<` of `rest` (type1_tag reads rest[1..] for the
    // same reason)
    type1_tag(rest).is_some()
        || starts_with_ci(rest, b"<!--")
        || starts_with_ci(rest, b"<?")
        || starts_with_ci(rest, b"<![CDATA[")
        || (starts_with_ci(rest, b"<!") && rest.len() > 2 && rest[2].is_ascii_alphabetic())
        || match html_block_type(rest, false) {
            6 => true,
            7 => tag_end(rest, 1)
                .is_some_and(|e| rest[e..].iter().all(|&b| b == b' ' || b == b'\t' || b == b'\r')),
            _ => false,
        }
}

/// does this line start an HTML block of any type (1-7)? a type-7 line cannot
/// interrupt an open paragraph, but with no paragraph open it is a block, so
/// lazy continuation tests need this stricter version than types 1-6
pub(crate) fn starts_html_block(rest: &[u8]) -> bool {
    html_block_opens(rest)
}

/// how an html block of types 1-5 ends. unlike types 6 and 7 these run over
/// blank lines, so an item that ends inside one keeps its blank lines
pub(crate) enum OpenEnd {
    Type1,
    Seq(&'static [u8]),
}

/// the end condition of the html block `rest` opens, for types 1-5
pub(crate) fn open_end(rest: &[u8]) -> Option<OpenEnd> {
    if type1_tag(rest).is_some() {
        Some(OpenEnd::Type1)
    } else if starts_with_ci(rest, b"<!--") {
        Some(OpenEnd::Seq(b"-->"))
    } else if starts_with_ci(rest, b"<?") {
        Some(OpenEnd::Seq(b"?>"))
    } else if starts_with_ci(rest, b"<![CDATA[") {
        Some(OpenEnd::Seq(b"]]>"))
    } else if starts_with_ci(rest, b"<!") && rest.len() > 2 && rest[2].is_ascii_alphabetic() {
        Some(OpenEnd::Seq(b">"))
    } else {
        None
    }
}

/// does this line close the open block?
pub(crate) fn open_end_hit(end: &OpenEnd, line: &[u8]) -> bool {
    match end {
        OpenEnd::Type1 => type1_end_hit(line),
        OpenEnd::Seq(s) => line.windows(s.len()).any(|w| w == *s),
    }
}

/// cmark's type-1 start: <script|pre|textarea|style + (spacechar | >),
/// where end-of-line counts as a spacechar
fn type1_tag(rest: &[u8]) -> Option<&'static [u8]> {
    BLOCK_TAGS
        .iter()
        .find(|tag| {
            rest.len() > tag.len()
                && eq_ci(&rest[1..1 + tag.len()], tag)
                // spec type-1 start: space, tab, end of line or `>` after the
                // tag name, never `/`: `<pre/>` is a *self-closing* tag and so
                // a type-7 block, while `<pre/` and `<pre/ >` are no block at
                // all. accepting `/` here made all three type 1
                && (rest.len() == tag.len() + 1
                    || matches!(rest[1 + tag.len()], b' ' | b'\t' | b'\n' | b'>'))
        })
        .copied()
}

/// classify the line: returns 1-7 or 0. `complete` restricts to the types that
/// may interrupt a paragraph (1-6)
pub(crate) fn html_block_type(rest: &[u8], complete: bool) -> u8 {
    if rest.len() < 2 || rest[0] != b'<' {
        return 0;
    }
    if type1_tag(rest).is_some() {
        return 1;
    }
    if starts_with_ci(rest, b"<!--") {
        return 2;
    }
    if rest[1] == b'?' {
        return 3;
    }
    if rest[1] == b'!' {
        if starts_with_ci(rest, b"<![CDATA[") {
            return 5;
        }
        if rest.len() > 2 && rest[2].is_ascii_alphabetic() {
            return 4;
        }
    }
    // type 6: optional '/' + block tag name + (spacechar | > | />);
    // end-of-line counts as a spacechar
    let mut j = 1;
    if rest.get(j) == Some(&b'/') {
        j += 1;
    }
    if let Some(name_len) = block_tagname_at(rest, j) {
        let after = rest.get(j + name_len).copied();
        if after.is_none()
            || matches!(after, Some(b' ') | Some(b'\t') | Some(b'\n') | Some(b'>'))
            || (after == Some(b'/') && rest.get(j + name_len + 1) == Some(&b'>'))
        {
            return 6;
        }
        // the name started with a block tag but is longer, so no type-6 start:
        // `<header-nav>`, `<table-of-contents>`, `<pe>` are generic block tags
        // whose complete form alone on a line is type 7 - bailing to 0 here
        // made every custom element named after a block tag render as
        // paragraph text. `complete` is the "may interrupt a paragraph" flag
        // and type 7 may not, so only its callers fall through
        if complete {
            return 0;
        }
    }
    if complete {
        return 0;
    }
    // type 7: complete open or close tag, then only spaces to EOL
    if tag_end(rest, 1).is_some() {
        return 7;
    }
    0
}

/// byte index just past a complete tag starting at `<` (s[0]=='<'), or None.
/// Handles `</name>`, comments handled by caller.
pub(crate) fn tag_end(s: &[u8], mut j: usize) -> Option<usize> {
    let n = s.len();
    if j >= n || !(s[j].is_ascii_alphabetic() || s[j] == b'/') {
        return None;
    }
    if s[j] == b'/' {
        j += 1; // closetag: </ name ws* >
        if j >= n || !s[j].is_ascii_alphabetic() {
            return None;
        }
        while j < n && (s[j].is_ascii_alphanumeric() || s[j] == b'-') {
            j += 1;
        }
        while j < n && (s[j] == b' ' || s[j] == b'\t') {
            j += 1;
        }
        if s.get(j) == Some(&b'>') {
            return Some(j + 1);
        }
        return None;
    }
    // opentag: < name (ws attribute)* ws* [/] >
    while j < n && (s[j].is_ascii_alphanumeric() || s[j] == b'-') {
        j += 1;
    }
    // whitespace already consumed while looking for '=' after a
    // valueless attribute: it still separates the next token
    let mut pending_ws = false;
    loop {
        let mut ws = pending_ws;
        pending_ws = false;
        while j < n && (s[j] == b' ' || s[j] == b'\t' || s[j] == b'\n') {
            j += 1;
            ws = true;
        }
        if j >= n {
            return None;
        }
        if s[j] == b'>' {
            return Some(j + 1);
        }
        if s[j] == b'/' && s.get(j + 1) == Some(&b'>') {
            return Some(j + 2);
        }
        // an attribute must be preceded by whitespace: `<m:abc>` is not a
        // tag (`:` cannot continue the tag name)
        if !ws {
            return None;
        }
        // attribute name
        if !(s[j].is_ascii_alphabetic() || s[j] == b':' || s[j] == b'_') {
            return None;
        }
        while j < n
            && (s[j] == b'-' || s[j] == b':' || s[j] == b'_' || s[j].is_ascii_alphanumeric())
        {
            j += 1;
        }
        let mut ws2 = false;
        while j < n && (s[j] == b' ' || s[j] == b'\t' || s[j] == b'\n') {
            j += 1;
            ws2 = true;
        }
        if j < n && s[j] == b'=' {
            j += 1;
            while j < n && (s[j] == b' ' || s[j] == b'\t' || s[j] == b'\n') {
                j += 1;
            }
            match s.get(j) {
                Some(&q @ (b'"' | b'\'')) => {
                    j += 1;
                    // jump to the next closing quote or newline: a newline is
                    // only a problem when the next byte is another one
                    loop {
                        j = crate::inline::simd_find(s, j, [q, b'\n']);
                        if j >= n {
                            return None;
                        }
                        if s[j] == q {
                            break;
                        }
                        if s.get(j + 1) == Some(&b'\n') {
                            return None; // blank line inside attribute value
                        }
                        j += 1;
                    }
                    j += 1;
                }
                Some(&b) if !is_ws_or_gt(b) && b != b'"' && b != b'\'' && b != b'=' && b != b'<' && b != b'`' =>
                {
                    while j < n
                        && !is_ws_or_gt(s[j])
                        && !matches!(s[j], b'"' | b'\'' | b'=' | b'<' | b'`')
                    {
                        j += 1;
                    }
                }
                _ => return None,
            }
            // an attribute value must be followed by whitespace or the
            // end of the tag: `href='bar'title=x` is not a valid open tag
            if j < n
                && !matches!(s[j], b' ' | b'\t' | b'\n' | b'>')
                && !(s[j] == b'/' && s.get(j + 1) == Some(&b'>'))
            {
                return None;
            }
        } else {
            // valueless attribute; any whitespace we skipped before the
            // failed '=' still counts as the separator for the next one
            pending_ws = ws2;
        }
    }
}

fn is_ws_or_gt(b: u8) -> bool {
    b == b' ' || b == b'\t' || b == b'\n' || b == b'>'
}

/// bit per first letter (a=0) of the block tag names: `<span..>`, `<div..>`
/// etc. skip the 56-name scan entirely when the byte cannot start one
const BT_FIRST: u32 = {
    let mut m = 0u32;
    let mut i = 0;
    while i < BLOCK_TAG_NAMES.len() {
        let c = BLOCK_TAG_NAMES[i][0];
        let letter = if c.is_ascii_uppercase() { c + 32 } else { c };
        if letter.is_ascii_alphabetic() {
            m |= 1 << (letter - b'a');
        }
        i += 1;
    }
    m
};

fn block_tagname_at(s: &[u8], j: usize) -> Option<usize> {
    let b0 = match s.get(j) {
        Some(&c) if c.is_ascii_alphabetic() => c,
        _ => return None,
    };
    let letter = if b0.is_ascii_uppercase() { b0 + 32 } else { b0 };
    if (BT_FIRST >> (letter - b'a')) & 1 == 0 {
        return None;
    }
    // longest match wins: `<param x>` is `param`, not `p` + junk
    BLOCK_TAG_NAMES
        .iter()
        .filter(|name| s.len() >= j + name.len() && eq_ci(&s[j..j + name.len()], name))
        .map(|name| name.len())
        .max()
}

/// consume an HTML block starting at `rest` (the current line already
/// fetched); returns true if one was recognized (lines consumed via pos).
pub(crate) fn html_block(
    c: &mut Converter,
    src: &[u8],
    pos: &mut usize,
    line: &[u8],
    rest: &[u8],
) -> bool {
    let n = src.len();
    let ty = html_block_type(rest, false);
    if ty == 0 {
        return false;
    }
    c.cr();
    // for type 7 the tag must be complete and followed only by spaces + EOL
    if ty == 7 {
        match tag_end(rest, 1) {
            Some(e) if rest[e..].iter().all(|&b| b == b' ' || b == b'\t' || b == b'\r') => {}
            _ => return false,
        }
    }

    enum End {
        Contains(&'static str),
        Type1,
        Blank,
    }
    let end = match ty {
        1 => End::Type1,
        2 => End::Contains("-->"),
        3 => End::Contains("?>"),
        4 => End::Contains(">"),
        5 => End::Contains("]]>"),
        _ => End::Blank,
    };

    // safe output: the whole block becomes one comment
    if c.opt.safe && !c.collect {
        c.out.push_str("<!-- raw HTML omitted -->\n");
    }
    let mut l = Some(line);
    loop {
        let cur = match l {
            Some(cur) => cur,
            None => return true,
        };
        // an absorbed lazy line carries our internal marker: strip it, the
        // html block takes the text verbatim either way
        let (cur, _) = super::strip_lazy_marker(cur);
        if !c.collect && !c.opt.safe {
            c.out.push_str(unsafe { std::str::from_utf8_unchecked(cur) });
            c.out.push('\n');
        }
        let done = match &end {
            End::Contains(seq) => std::str::from_utf8(cur).is_ok_and(|s| s.contains(seq)),
            End::Type1 => type1_end_hit(cur),
            End::Blank => false,
        };
        if done || *pos >= n {
            return true;
        }
        let le = super::line_end(src, *pos);
        let next_line = &src[*pos..le];
        *pos = if le < n { le + 1 } else { le };
        if matches!(end, End::Blank) && super::is_blank(next_line) {
            return true; // blank line ends types 6/7
        }
        l = Some(next_line);
    }
}

/// inline raw HTML tag/comment at `i`; returns the index just past it. the
/// caller passes monotone cursors so an unclosed construct does not rescan to
/// the end of the input at every `<`: `c3` caches the next `-->`, `]]>`, `?>`
/// and `>` positions, and `cmt`/`pi` hold the `-->`/`?>` results the span
/// scanner already asked for. a comment or PI body can hide `>`s, so those
/// paths invalidate the caller's `gt` cursor when they consume past it.
pub(crate) fn inline_raw_bounds(
    t: &[u8],
    i: usize,
    c3: &mut Cursor3,
    gt: &mut usize,
    cmt: &mut usize,
    pi: &mut usize,
) -> Option<usize> {
    let n = t.len();
    if i + 2 >= n || t[i] != b'<' {
        return None;
    }
    if starts_with_ci(&t[i..], b"<!--") {
        // `<!-->` and `<!--->` are complete (empty) comments on their own: the
        // two cases cmark's scanner takes before searching for the terminator
        if t.get(i + 4) == Some(&b'>') {
            return Some(i + 5);
        }
        if t.get(i + 4) == Some(&b'-') && t.get(i + 5) == Some(&b'>') {
            return Some(i + 6);
        }
        let j = if *cmt < i + 4 { c3.at(t, b"-->", i + 4) } else { *cmt };
        if j + 3 <= n {
            c3.set(b"-->", j + 3);
            *cmt = usize::MAX;
            *gt = usize::MAX; // the comment body may have contained `>`s
            return Some(j + 3);
        }
        return None;
    }
    if starts_with_ci(&t[i..], b"<![CDATA[") {
        // ends at the first `]]>` anywhere in the span (terminators are
        // not line-local); the cursor keeps an unclosed flood linear
        let j = c3.at(t, b"]]>", i + 9);
        if j + 3 <= n {
            c3.set(b"]]>", j + 3);
            return Some(j + 3);
        }
        return None;
    }
    if t[i + 1] == b'?' {
        // a PI ends at the first `?>` anywhere in the span (cmark's
        // scanner does not stop at newlines here)
        let j = if *pi < i + 2 { c3.at(t, b"?>", i + 2) } else { *pi };
        if j + 2 <= n {
            c3.set(b"?>", j + 2);
            *pi = usize::MAX; // force a fresh scan at the next `<?`
            *gt = usize::MAX; // the PI body may have contained `>`s
            return Some(j + 2);
        }
        return None;
    }
    if t[i + 1] == b'!' && t.get(i + 2).is_some_and(|b| b.is_ascii_alphabetic()) {
        // a declaration ends at the first `>` in the span: its content is "any
        // characters except >", and line breaks are characters, so a `>` on a
        // later line still closes it (spec and cmark agree). the search is a
        // cursor like the others, so an unclosed flood of `<!X` stays linear
        let j = c3.gt_at(t, i + 2);
        if j < n {
            return Some(j + 1);
        }
        return None;
    }
    // tag_end inspects the optional '/' itself
    tag_end(&t[i..], 1).map(|e| i + e)
}

/// cached positions of the next `-->`, `]]>`, `?>` and `>` within one text
/// span (the raw-HTML forms whose terminator is not the byte the scanner
/// already stops on). without a cache every unclosed `<!--` rescans to the end
/// of the input, which is quadratic; the cache is per span, so reset() clears
/// it or positions from the previous span leak in
#[derive(Default)]
pub(crate) struct Cursor3 {
    arrow: [u8; 3],
    cdata: [u8; 3],
    qmark: [u8; 2],
    pos_arrow: isize,
    pos_cdata: isize,
    pos_qmark: isize,
    pos_gt: isize,
}

/// "this span holds no further occurrence": the scan reached the end, so
/// every later search in the same span answers in O(1)
const EXHAUSTED: isize = -2;
/// "no cached position yet"
const UNKNOWN: isize = -1;

/// the shared walk behind every cursor: `hit` tests the bytes at j, `sl` is how
/// many a match needs. a cached position behind `from` is stale - an earlier
/// construct already passed it - and must not be handed back, or the caller
/// builds a node that ends before it starts; the rescan still *starts* there,
/// so each byte is walked once per span and the scan stays amortized linear
fn walk(t: &[u8], pos: &mut isize, from: usize, sl: usize, hit: impl Fn(&[u8]) -> bool) -> usize {
    if *pos == EXHAUSTED {
        return t.len();
    }
    if *pos >= 0 && (*pos as usize) >= from {
        return *pos as usize;
    }
    let start = if *pos >= 0 { *pos as usize } else { from };
    let mut j = start;
    while j + sl <= t.len() {
        if j >= from && hit(&t[j..]) {
            *pos = j as isize;
            return j;
        }
        j += 1;
    }
    *pos = EXHAUSTED;
    t.len()
}

impl Cursor3 {
    pub(crate) fn new() -> Cursor3 {
        Cursor3::default()
    }

    /// drop all cached positions (new inline span)
    pub(crate) fn reset(&mut self) {
        self.pos_arrow = UNKNOWN;
        self.pos_cdata = UNKNOWN;
        self.pos_qmark = UNKNOWN;
        self.pos_gt = UNKNOWN;
    }

    /// position of the first `seq` at or after `from`; t.len() if none
    pub(crate) fn at(&mut self, t: &[u8], seq: &[u8], from: usize) -> usize {
        let (cache, pos) = if seq == b"-->" {
            (&mut self.arrow[..], &mut self.pos_arrow)
        } else if seq == b"]]>" {
            (&mut self.cdata[..], &mut self.pos_cdata)
        } else {
            (&mut self.qmark[..], &mut self.pos_qmark)
        };
        if *cache != *seq {
            cache[..seq.len()].copy_from_slice(seq);
            *pos = UNKNOWN;
        }
        let sl = seq.len();
        walk(t, pos, from, sl, |s| &s[..sl] == seq)
    }

    /// position of the first `>` at or after `from`; t.len() if none
    pub(crate) fn gt_at(&mut self, t: &[u8], from: usize) -> usize {
        walk(t, &mut self.pos_gt, from, 1, |s| s[0] == b'>')
    }

    /// record where the last successful scan ended (next search starts
    /// just past the terminator we consumed)
    pub(crate) fn set(&mut self, seq: &[u8], p: usize) {
        match seq {
            b"-->" => self.pos_arrow = p as isize,
            b"]]>" => self.pos_cdata = p as isize,
            _ => self.pos_qmark = p as isize,
        }
    }
}

pub(crate) fn starts_with_ci(s: &[u8], prefix: &[u8]) -> bool {
    s.len() >= prefix.len() && eq_ci(&s[..prefix.len()], prefix)
}

fn eq_ci(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b.iter()).all(|(&x, &y)| x.eq_ignore_ascii_case(&y))
}

/// a type-7 candidate is a block only when nothing but spaces follows its tag
pub(crate) fn type7_tail_ok(rest: &[u8]) -> bool {
    matches!(tag_end(rest, 1), Some(e) if rest[e..].iter().all(|&b| b == b' ' || b == b'\t' || b == b'\r'))
}

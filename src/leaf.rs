//! which leaf block, if any, a gathered line sits in.
//!
//! the quote and list gatherers collect a container's lines before parsing
//! them, and decide as they go whether an unmarked line is a lazy paragraph
//! continuation. that is only legal while the innermost open block is a
//! paragraph: after the contents of a fenced code block or an html block the
//! line ends the container, and gathered as lazy it lands inside the code
//! with the internal marker byte still on it. `opens_paragraph` is stateless
//! and cannot tell, so the gatherers keep one of these per container.
//!
//! it follows the stack of containers nested inside the buffer (quote
//! markers, list item indents, a bounded number of levels) from line to line,
//! the way a line-by-line parser would: a line that does not carry a
//! container's prefix closes it and everything inside it, unless it is a lazy
//! paragraph line, which keeps them all open. a fence or html block lives
//! inside the innermost container and dies with it.

use super::*;

/// nested containers tracked inside one buffer; a deeper chain disables the
/// tracker for that buffer, which is the old behaviour
const MAX_CHAIN: usize = 16;

#[derive(Clone, Copy)]
enum Pre {
    Quote,
    /// a list item whose content starts this many columns in
    List(u16),
}

pub(crate) struct Leaf {
    fence: Option<(u8, usize)>,
    /// html block of types 1-5: open until its end condition
    end: Option<html::OpenEnd>,
    /// html block of types 6 and 7: open until a blank line
    to_blank: bool,
    /// the open containers inside the buffer, outermost first
    stack: [Pre; MAX_CHAIN],
    n: usize,
    /// how many of them the open leaf block is inside
    depth: usize,
    /// the chain got deeper than MAX_CHAIN: no tracking from here on
    lost: bool,
}

/// the text of `rest` after one container prefix, None if it does not carry it
fn eat(p: Pre, rest: &[u8]) -> Option<&[u8]> {
    match p {
        Pre::Quote => {
            let (ind, k) = lead(rest);
            if ind >= 4 || rest.get(k) != Some(&b'>') {
                return None;
            }
            let t = &rest[k + 1..];
            Some(if matches!(t.first(), Some(b' ' | b'\t')) { &t[1..] } else { t })
        }
        Pre::List(w) => {
            if vis_indent(rest) < usize::from(w) {
                return None;
            }
            Some(&rest[dedent(rest, 0, usize::from(w)).0..])
        }
    }
}

/// a container marker at the start of `rest`: the prefix and the text after it
fn marker(rest: &[u8]) -> Option<(Pre, &[u8])> {
    let (ind, k) = lead(rest);
    if ind >= 4 || k >= rest.len() {
        return None;
    }
    let t = &rest[k..];
    match t[0] {
        b'>' => {
            let used = 1 + usize::from(matches!(t.get(1), Some(b' ' | b'\t')));
            Some((Pre::Quote, &t[used..]))
        }
        b'-' | b'*' | b'+' | b'0'..=b'9' => {
            let m = if t[0].is_ascii_digit() {
                let d = byte_run_digits(t);
                if d > 9 || !matches!(t.get(d), Some(b'.' | b')')) {
                    return None;
                }
                d + 1
            } else {
                // a thematic break (`* * *`) is no list marker; it needs a
                // second marker byte right after the first run of spaces, so
                // the full scan runs only then
                if t[1..].iter().find(|&&b| b != b' ' && b != b'\t') == Some(&t[0]) && is_thematic(t) {
                    return None;
                }
                1
            };
            if !matches!(t.get(m), Some(b' ' | b'\t')) {
                return None;
            }
            // one to four spaces belong to the marker, more means one
            let sp = t[m..].iter().take_while(|&&b| b == b' ').count();
            let sp = if (1..=4).contains(&sp) { sp } else { 1 };
            Some((Pre::List((ind + m + sp) as u16), &t[m + sp..]))
        }
        _ => None,
    }
}

impl Leaf {
    pub(crate) fn new() -> Leaf {
        Leaf {
            fence: None,
            end: None,
            to_blank: false,
            stack: [Pre::Quote; MAX_CHAIN],
            n: 0,
            depth: 0,
            lost: false,
        }
    }

    fn is_open(&self) -> bool {
        self.fence.is_some() || self.end.is_some() || self.to_blank
    }

    fn reset(&mut self) {
        self.fence = None;
        self.end = None;
        self.to_blank = false;
    }

    /// a blank line: ends an html block of type 6 or 7, nothing else
    pub(crate) fn blank(&mut self) {
        self.to_blank = false;
    }

    /// feed the next non-blank line of the container buffer. true if the line
    /// belongs to a fence or html block, whether it opens, continues or
    /// closes one: it is then no paragraph text, and no lazy line may follow.
    /// `para_before` says a paragraph was open above it (an html block of
    /// type 7 cannot interrupt one)
    pub(crate) fn line(&mut self, content: &[u8], para_before: bool) -> bool {
        if self.lost {
            return false;
        }
        // the common case, a plain text line outside any container or block
        // we track, needs none of the machinery below
        if self.n == 0 && !self.is_open() {
            match content.iter().find(|&&b| !matches!(b, b' ' | b'\t' | b'\r')) {
                Some(b'>' | b'-' | b'*' | b'+' | b'0'..=b'9' | b'`' | b'~' | b'<') => {}
                _ => return false,
            }
        }
        if self.is_open() {
            // inside the block while the line still carries the prefixes of
            // every container the block is in
            let mut rest = content;
            let mut inside = true;
            for p in self.stack.iter().take(self.depth) {
                match eat(*p, rest) {
                    Some(r) => rest = r,
                    None => {
                        inside = false;
                        break;
                    }
                }
            }
            if inside {
                if self.fence.is_some() {
                    fence_transition(&mut self.fence, rest);
                } else if let Some(end) = &self.end {
                    if html::open_end_hit(end, rest) {
                        self.end = None;
                    }
                }
                return true;
            }
            // a container the block was in is over, and the block with it
            self.reset();
        }
        // follow the container stack as far as this line carries it
        let mut rest = content;
        let mut m = 0;
        while m < self.n {
            match eat(self.stack[m], rest) {
                Some(r) => {
                    rest = r;
                    m += 1;
                }
                None => break,
            }
        }
        if m < self.n {
            // a lazy paragraph line keeps every container open
            if para_before {
                let (ind, k) = lead(rest);
                if k < rest.len() && (ind >= 4 || !starts_block(&rest[k..])) {
                    return false;
                }
            }
            self.n = m;
        }
        // containers this line opens
        while let Some((p, after)) = marker(rest) {
            if self.n == MAX_CHAIN {
                self.lost = true;
                return false;
            }
            self.stack[self.n] = p;
            self.n += 1;
            rest = after;
        }
        let (ind, k) = lead(rest);
        if ind >= 4 || k >= rest.len() {
            return false;
        }
        let t = &rest[k..];
        let mut f = None;
        fence_transition(&mut f, t);
        if f.is_some() {
            self.fence = f;
        } else if t[0] == b'<' {
            if let Some(end) = html::open_end(t) {
                // the opening line may close it too: then it is only this line
                if !html::open_end_hit(&end, t) {
                    self.end = Some(end);
                }
            } else if starts_block(t) || (!para_before && html::starts_html_block(t)) {
                self.to_blank = true;
            } else {
                return false;
            }
        } else {
            return false;
        }
        self.depth = self.n;
        true
    }
}

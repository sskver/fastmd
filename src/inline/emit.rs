//! turning the resolved node list into output html

use super::*;

impl Converter {
    // ----------------------------------------------------------------
    // emit
    // ----------------------------------------------------------------

    /// walk the flat node range emitting html. emphasis wrappers come from
    /// the match chains: a closer node heads the run of matches it took
    /// (its close tags, innermost first) and an opener node heads the
    /// chain of matches it started (its open tags, outermost first). a
    /// node's own text comes between the two, which is how cmark orders
    /// the split remnants of a run that closes one pair and opens another.
    pub(super) fn emit<const AL: bool>(&mut self, t: &[u8], nodes: &mut [N], ms: &[M], lo: usize, hi: usize, depth: u32) {
        let mut i = lo;
        // monotone pointer into ms for the close runs (match order =
        // closer order, so runs appear in increasing i)
        let mut p = 0usize;
        while i < hi {
            // close tags due at this node (innermost first)
            if nodes[i].k == Kind::Delim && nodes[i].flags & F_SPAN != 0 {
                while p < ms.len() && ms[p].ci < i as u32 {
                    p += 1; // deeper-level entries consumed by recursion
                }
                while p < ms.len() && ms[p].ci == i as u32 {
                    self.wrap_tag(ms[p].tag, true);
                    p += 1;
                }
            }
            // extended autolinks: emails are found in merged runs of plain
            // text, outside link labels
            if AL && self.al.has_at && self.al.in_link == 0 && is_run_node(&nodes[i]) {
                i = self.emit_run(t, nodes, i, hi);
                continue;
            }
            let nd = &mut nodes[i];
            match nd.k {
                Kind::Text => {
                    let (s, e) = (nd.s as usize, nd.e as usize);
                    escape_html_to(&t[s..e], &mut self.out, ESC_INLINE);
                }
                Kind::Esc => {
                    // escaped punctuation is ordinary text: `"` `<` `>` come
                    // back as entities, never raw
                    let bytes = [nd.c];
                    escape_html_to(&bytes, &mut self.out, Esc::Raw);
                }
                Kind::Open => {
                    if nd.n == 1 {
                        self.out.push_str("![");
                    } else {
                        self.out.push('[');
                    }
                }
                Kind::Delim => {
                    // for '~' the count is pairs; '*' and '_' count chars
                    let rep = if nd.c != b'~' || nd.flags & F_ONE != 0 { nd.n } else { nd.n * 2 };
                    for _ in 0..rep {
                        self.out.push(nd.c as char);
                    }
                }
                Kind::Code => {
                    let (s, e) = (nd.s as usize, nd.e as usize);
                    self.out.push_str("<code>");
                    write_code_content(&mut self.out, &t[s..e]);
                    self.out.push_str("</code>");
                }
                Kind::Html => {
                    let (s, e) = (nd.s as usize, nd.e as usize);
                    if self.opt.safe {
                        self.out.push_str("<!-- raw HTML omitted -->");
                    } else {
                        self.out
                            .push_str(unsafe { std::str::from_utf8_unchecked(&t[s..e]) });
                    }
                }
                Kind::Autolink => {
                    let (s, e) = (nd.s as usize, nd.e as usize);
                    let inner = &t[s..e];
                    self.out.push_str("<a href=\"");
                    if !has_uri_scheme(inner) {
                        self.out.push_str("mailto:");
                    }
                    if !(self.opt.safe && is_dangerous_url(inner)) {
                        encode_dest(&mut self.out, inner);
                    }
                    self.out.push_str("\">");
                    escape_html_to(inner, &mut self.out, Esc::Raw);
                    self.out.push_str("</a>");
                }
                Kind::Link => {
                    if depth >= crate::MAX_DEPTH {
                        // too deep for another frame: render the label
                        // inline without the <a> wrapper
                        i += 1;
                        continue;
                    }
                    let ce = nd.e as usize;
                    let p = nd.pay.take().unwrap();
                    #[cfg(feature = "hooks")]
                    let p = self.rewrite_dest(p);
                    self.out.push_str("<a href=\"");
                    if !(self.opt.safe && is_dangerous_url(&p.dest)) {
                        encode_dest(&mut self.out, &p.dest);
                    }
                    self.out.push('"');
                    if let Some(ti) = &p.title {
                        self.emit_title(ti);
                    }
                    self.out.push('>');
                    if AL {
                        self.al.in_link += 1;
                    }
                    self.emit::<AL>(t, &mut *nodes, ms, i + 1, ce, depth + 1);
                    if AL {
                        self.al.in_link -= 1;
                    }
                    self.out.push_str("</a>");
                    self.reclaim(p);
                    i = ce;
                    continue;
                }
                Kind::Image => {
                    let ce = nd.e as usize;
                    let p = nd.pay.take().unwrap();
                    #[cfg(feature = "hooks")]
                    let p = self.rewrite_dest(p);
                    self.out.push_str("<img src=\"");
                    if !(self.opt.safe && is_dangerous_url(&p.dest)) {
                        encode_dest(&mut self.out, &p.dest);
                    }
                    self.out.push_str("\" alt=\"");
                    self.emit_alt(t, nodes, i + 1, ce, depth + 1);
                    self.out.push('"');
                    if let Some(ti) = &p.title {
                        self.emit_title(ti);
                    }
                    self.out.push_str(" />");
                    recycle(nodes, i + 1, ce, &mut self.paypool, &mut self.spanstack);
                    self.reclaim(p);
                    i = ce;
                    continue;
                }
                Kind::Bare => {
                    let (s, e) = (nd.s as usize, nd.e as usize);
                    let inner = &t[s..e];
                    self.out.push_str("<a href=\"");
                    self.out.push_str(match nd.c {
                        1 => "http://",
                        2 => "mailto:",
                        _ => "",
                    });
                    encode_dest_raw(&mut self.out, inner);
                    self.out.push_str("\">");
                    escape_html_to(inner, &mut self.out, Esc::Raw);
                    self.out.push_str("</a>");
                }
                Kind::Soft => self.out.push('\n'),
                Kind::Br => self.out.push_str("<br />\n"),
                Kind::FnRef => {
                    let p = nd.pay.take().unwrap();
                    // SAFETY: the markup is built from String bytes, valid UTF-8
                    self.out
                        .push_str(unsafe { std::str::from_utf8_unchecked(&p.dest) });
                    self.reclaim(p);
                }
            }
            // open tags started at this node (outermost first)
            if nodes[i].k == Kind::Delim {
                let mut k = nodes[i].e;
                while k != NO_NEXT {
                    let m = &ms[k as usize];
                    self.wrap_tag(m.tag, false);
                    k = m.next;
                }
            }
            i += 1;
        }
    }

    /// write the plain-text nodes from `i` on as one run, then link the emails
    /// in what was written. a run is what cmark-gfm calls one text node after
    /// it merges neighbours: text, escapes, delimiter runs that matched
    /// nothing, and brackets that stayed literal
    #[inline(never)]
    pub(super) fn emit_run(&mut self, t: &[u8], nodes: &[N], i: usize, hi: usize) -> usize {
        let start = self.out.len();
        let mut j = i;
        while j < hi && is_run_node(&nodes[j]) {
            let nd = &nodes[j];
            match nd.k {
                Kind::Text => escape_html_to(&t[nd.s as usize..nd.e as usize], &mut self.out, ESC_INLINE),
                Kind::Esc => escape_html_to(&[nd.c], &mut self.out, Esc::Raw),
                Kind::Open => self.out.push_str(if nd.n == 1 { "![" } else { "[" }),
                _ => {
                    let rep = if nd.c != b'~' || nd.flags & F_ONE != 0 { nd.n } else { nd.n * 2 };
                    for _ in 0..rep {
                        self.out.push(nd.c as char);
                    }
                }
            }
            j += 1;
        }
        if simd_find(self.out.as_bytes(), start, *b"@") < self.out.len() {
            let written = self.out.split_off(start);
            let mut found = Vec::new();
            autolink::emails(written.as_bytes(), &mut found);
            let mut at = 0;
            for (s, e, mailto) in found {
                self.out.push_str(&written[at..s]);
                self.out.push_str("<a href=\"");
                if mailto {
                    self.out.push_str("mailto:");
                }
                self.out.push_str(&written[s..e]);
                self.out.push_str("\">");
                self.out.push_str(&written[s..e]);
                self.out.push_str("</a>");
                at = e;
            }
            self.out.push_str(&written[at..]);
        }
        j
    }

    #[inline]
    pub(super) fn wrap_tag(&mut self, tag: u8, close: bool) {
        let s: &str = match (tag, close) {
            (0, false) => "<em>",
            (0, true) => "</em>",
            (1, false) => "<strong>",
            (1, true) => "</strong>",
            _ => {
                if close {
                    "</del>"
                } else {
                    "<del>"
                }
            }
        };
        self.out.push_str(s);
    }

    #[inline]
    pub(super) fn reclaim(&mut self, mut p: Box<Pay>) {
        p.dest.clear();
        p.title = None;
        self.paypool.push(p);
    }

    pub(super) fn emit_title(&mut self, ti: &[u8]) {
        self.out.push_str(" title=\"");
        escape_html_to(ti, &mut self.out, ESC_TITLE);
        self.out.push('"');
    }

    /// image alt: the plain text content of the children, escaped for an
    /// attribute (links inside contribute their text, not markup).
    /// emphasis wrappers contribute nothing: their remaining delimiter
    /// chars are already in the node counts.
    pub(super) fn emit_alt(&mut self, t: &[u8], nodes: &[N], lo: usize, hi: usize, depth: u32) {
        if depth >= crate::MAX_DEPTH {
            return; // deeper content contributes nothing to this alt
        }
        let mut i = lo;
        while i < hi {
            let nd = &nodes[i];
            match nd.k {
                Kind::Text => {
                    escape_html_to(&t[nd.s as usize..nd.e as usize], &mut self.out, ESC_TITLE)
                }
                Kind::Esc => {
                    let bytes = [nd.c];
                    escape_html_to(&bytes, &mut self.out, Esc::Raw);
                }
                Kind::Delim => {
                    let bytes = [nd.c];
                    // for '~' the count is pairs; '*' and '_' count chars
                    let rep = if nd.c != b'~' || nd.flags & F_ONE != 0 { nd.n } else { nd.n * 2 };
                    for _ in 0..rep {
                        escape_html_to(&bytes, &mut self.out, Esc::Raw);
                    }
                }
                Kind::Open => {
                    if nd.n == 1 {
                        self.out.push_str("![");
                    } else {
                        self.out.push('[');
                    }
                }
                Kind::Code => write_code_content(&mut self.out, &t[nd.s as usize..nd.e as usize]),
                // cmark's render_plain escapes raw HTML into the alt attribute
                // (it is not dropped); an autolink contributes its escaped URL
                Kind::Html => {
                    escape_html_to(&t[nd.s as usize..nd.e as usize], &mut self.out, ESC_TITLE)
                }
                Kind::Autolink => escape_html_to(
                    &t[nd.s as usize..nd.e as usize],
                    &mut self.out,
                    ESC_TITLE,
                ),
                Kind::Bare => escape_html_to(&t[nd.s as usize..nd.e as usize], &mut self.out, Esc::Raw),
                // a nested link or image contributes its children's text, and
                // those children sit right here in the array, so the walk just
                // continues through them: recursing re-walks the range once per
                // nesting level, which is quadratic on a chain of nested
                // images, and cmark's render_plain is one flat pass too
                Kind::Link | Kind::Image => {}
                // a footnote reference in alt text counts (it resolved at
                // scan time) but contributes nothing to the attribute
                Kind::FnRef => {}
                Kind::Soft | Kind::Br => self.out.push(' '),
            }
            i += 1;
        }
    }

}

#[cfg(feature = "hooks")]
impl Converter {
    /// let the hooks rewrite a link or image destination
    pub(super) fn rewrite_dest(&mut self, mut p: Box<Pay>) -> Box<Pay> {
        if let (Some(h), true) = (self.hooks, self.hook_mask & crate::hooks::LINK != 0) {
            let mut s = String::from_utf8_lossy(&p.dest).into_owned();
            // SAFETY: set by `to_html_with` for the length of the call
            unsafe { (*h).link_dest(&mut s) };
            p.dest = s.into_bytes();
        }
        p
    }
}

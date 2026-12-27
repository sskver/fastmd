//! turning the resolved node list into output html

use super::*;

impl Converter<'_> {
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
        // closer order, so runs appear in increasing i). the start is searched for: walking there
        // from the first match, once per link, was quadratic in links with emphasis inside
        let mut p = if lo == 0 { 0 } else { ms.partition_point(|m| (m.ci as usize) < lo) };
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
                    if self.text_clean {
                        push_run(&mut self.out, &t[s..e]);
                    } else {
                        escape_html_to(&t[s..e], &mut self.out, ESC_INLINE);
                    }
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
                    } else if !self.html_inline_hook(&t[s..e]) {
                        self.out
                            .push_str(unsafe { std::str::from_utf8_unchecked(&t[s..e]) });
                    }
                }
                Kind::Autolink => {
                    let (s, e) = (nd.s as usize, nd.e as usize);
                    let inner = &t[s..e];
                    let mailto = !has_uri_scheme(inner);
                    let edit = self.autolink_hook(if mailto { "mailto:" } else { "" }, inner, true);
                    let unwrap = edit.as_ref().is_some_and(|e| e.unwrap);
                    if !unwrap {
                        self.out.push_str("<a href=\"");
                        match edit.as_ref().and_then(|e| e.dest.as_deref()) {
                            Some(d) => self.write_dest(&[], Some(d)),
                            None => {
                                if mailto {
                                    self.out.push_str("mailto:");
                                }
                                self.write_dest(inner, None);
                            }
                        }
                        self.out.push('"');
                        if let Some(e) = &edit {
                            crate::hooks::push_attrs(&mut self.out, &e.attrs);
                        }
                        self.out.push('>');
                    }
                    escape_html_to(inner, &mut self.out, Esc::Raw);
                    if !unwrap {
                        self.out.push_str("</a>");
                    }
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
                    let edit = self.link_hook(&p, t, &*nodes, i + 1, ce);
                    let unwrap = edit.as_ref().is_some_and(|e| e.unwrap);
                    if !unwrap {
                        self.out.push_str("<a href=\"");
                        self.write_dest(&p.dest, edit.as_ref().and_then(|e| e.dest.as_deref()));
                        self.out.push('"');
                        self.write_title(p.title.as_deref(), edit.as_ref().and_then(|e| e.title.as_ref()));
                        if let Some(e) = &edit {
                            crate::hooks::push_attrs(&mut self.out, &e.attrs);
                        }
                        self.out.push('>');
                    }
                    if AL {
                        self.al.in_link += 1;
                    }
                    self.emit::<AL>(t, &mut *nodes, ms, i + 1, ce, depth + 1);
                    if AL {
                        self.al.in_link -= 1;
                    }
                    if !unwrap {
                        self.out.push_str("</a>");
                    }
                    self.reclaim(p);
                    i = ce;
                    continue;
                }
                Kind::Image => {
                    let ce = nd.e as usize;
                    let p = nd.pay.take().unwrap();
                    let edit = self.image_hook(&p, t, &*nodes, i + 1, ce);
                    if let Some(e) = &edit {
                        self.out.push_str(&e.before);
                    }
                    if let Some(r) = edit.as_ref().and_then(|e| e.replace.as_deref()) {
                        // a hook wrote the whole element
                        self.out.push_str(r);
                    } else {
                        self.out.push_str("<img src=\"");
                        self.write_dest(&p.dest, edit.as_ref().and_then(|e| e.src.as_deref()));
                        self.out.push_str("\" alt=\"");
                        match edit.as_ref().and_then(|e| e.alt.as_deref()) {
                            Some(a) => escape_html_to(a.as_bytes(), &mut self.out, Esc::Raw),
                            None => self.emit_alt(t, nodes, i + 1, ce, depth + 1),
                        }
                        self.out.push('"');
                        self.write_title(p.title.as_deref(), edit.as_ref().and_then(|e| e.title.as_ref()));
                        if let Some(e) = &edit {
                            crate::hooks::push_attrs(&mut self.out, &e.attrs);
                        }
                        self.out.push_str(" />");
                    }
                    if let Some(e) = &edit {
                        self.out.push_str(&e.after);
                    }
                    recycle(nodes, i + 1, ce, &mut self.paypool, &mut self.spanstack);
                    self.reclaim(p);
                    i = ce;
                    continue;
                }
                Kind::Bare => {
                    let (s, e) = (nd.s as usize, nd.e as usize);
                    let inner = &t[s..e];
                    let prefix = match nd.c {
                        1 => "http://",
                        _ => "",
                    };
                    let edit = self.autolink_hook(prefix, inner, false);
                    let unwrap = edit.as_ref().is_some_and(|e| e.unwrap);
                    if !unwrap {
                        self.out.push_str("<a href=\"");
                        match edit.as_ref().and_then(|e| e.dest.as_deref()) {
                            Some(d) => self.write_dest(&[], Some(d)),
                            None => {
                                self.out.push_str(prefix);
                                encode_dest_raw(&mut self.out, inner);
                            }
                        }
                        self.out.push('"');
                        if let Some(e) = &edit {
                            crate::hooks::push_attrs(&mut self.out, &e.attrs);
                        }
                        self.out.push('>');
                    }
                    escape_html_to(inner, &mut self.out, Esc::Raw);
                    if !unwrap {
                        self.out.push_str("</a>");
                    }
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
                Kind::Text if self.text_clean => push_run(&mut self.out, &t[nd.s as usize..nd.e as usize]),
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
                // an email has no character that needs escaping, so the written text is the source text
                let edit = self.autolink_hook(if mailto { "mailto:" } else { "" }, &written.as_bytes()[s..e], false);
                let unwrap = edit.as_ref().is_some_and(|x| x.unwrap);
                if !unwrap {
                    self.out.push_str("<a href=\"");
                    match edit.as_ref().and_then(|x| x.dest.as_deref()) {
                        Some(d) => self.write_dest(&[], Some(d)),
                        None => {
                            if mailto {
                                self.out.push_str("mailto:");
                            }
                            self.out.push_str(&written[s..e]);
                        }
                    }
                    self.out.push('"');
                    if let Some(x) = &edit {
                        crate::hooks::push_attrs(&mut self.out, &x.attrs);
                    }
                    self.out.push('>');
                }
                self.out.push_str(&written[s..e]);
                if !unwrap {
                    self.out.push_str("</a>");
                }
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

    /// a destination: the one a hook chose (already resolved, percent-encoded here) or the parsed
    /// one. the url policy of safe mode looks at what is written, so a hook cannot get past it
    pub(super) fn write_dest(&mut self, raw: &[u8], over: Option<&str>) {
        match over {
            Some(s) => {
                if !(self.opt.safe && is_dangerous_url(s.as_bytes())) {
                    encode_dest_raw(&mut self.out, s.as_bytes());
                }
            }
            None => {
                if !(self.opt.safe && is_dangerous_url(raw)) {
                    encode_dest(&mut self.out, raw);
                }
            }
        }
    }

    /// a title attribute: the one a hook chose, or the parsed one
    pub(super) fn write_title(&mut self, raw: Option<&[u8]>, over: Option<&Option<String>>) {
        match over {
            Some(Some(t)) => {
                self.out.push_str(" title=\"");
                escape_html_to(t.as_bytes(), &mut self.out, Esc::Raw);
                self.out.push('"');
            }
            Some(None) => {}
            None => {
                if let Some(ti) = raw {
                    self.emit_title(ti);
                }
            }
        }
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

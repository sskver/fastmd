//! html output from the block tree

use super::doc::*;
use super::*;

impl Converter<'_> {
    pub(crate) fn render_doc(&mut self, src: &[u8], d: &Doc) {
        if d.has_fn {
            self.register_footnotes(src, d);
        }
        self.render_children(src, d, ROOT);
    }

    /// every footnote definition is known before the first reference is rendered: a note may be
    /// cited above its definition. the first definition of a label owns it
    pub(crate) fn register_footnotes(&mut self, src: &[u8], d: &Doc) {
        let fns = self.fns.get_or_insert_with(|| Box::new(footnotes::Fns::new()));
        for n in &d.nodes {
            if n.kind != K::FnDef {
                continue;
            }
            let l = d.lines[n.l0 as usize];
            let label = line_text(src, &l);
            let key = refs::normalize(label);
            if !fns.defs.contains_key(&key) {
                let mut clean = String::new();
                inline::encode_dest(&mut clean, label);
                fns.defs.insert(key, fns.list.len());
                fns.list.push(footnotes::FnDef { clean, body: String::new(), splice: 0, rendered: false, number: 0, occ: 0 });
            }
        }
    }

    /// the children of `top`, and what is below them
    fn render_children(&mut self, src: &[u8], d: &Doc, top: u32) {
        let mut i = d.nodes[top as usize].first_child;
        if i == NIL {
            return;
        }
        'outer: loop {
            self.enter(src, d, i);
            let n = &d.nodes[i as usize];
            if matches!(n.kind, K::Quote | K::List | K::Item | K::Table | K::Row) && n.first_child != NIL {
                i = n.first_child;
                continue;
            }
            loop {
                if matches!(d.nodes[i as usize].kind, K::Quote | K::List | K::Item | K::Table | K::Row) {
                    self.exit(d, i);
                }
                let n = &d.nodes[i as usize];
                if n.next != NIL {
                    i = n.next;
                    continue 'outer;
                }
                i = n.parent;
                if i == top {
                    break 'outer;
                }
            }
        }
    }

    /// a footnote definition renders into a buffer of its own, in document order, so that the
    /// references inside it are numbered where cmark-gfm numbers them
    fn render_footnote_def(&mut self, src: &[u8], d: &Doc, n: &Node, id: u32) {
        let l = d.lines[n.l0 as usize];
        let label = line_text(src, &l);
        let key = refs::normalize(label);
        let saved = std::mem::take(&mut self.out);
        self.render_children(src, d, id);
        let body = std::mem::replace(&mut self.out, saved);
        let splice = match body.strip_suffix("</p>\n") {
            Some(_) => body.rfind("</p>").unwrap(),
            None => body.len(),
        };
        let fns = self.fns.get_or_insert_with(|| Box::new(footnotes::Fns::new()));
        if let Some(idx) = fns.defs.get(&key).copied() {
            let f = &mut fns.list[idx];
            if !f.rendered {
                f.body = body;
                f.splice = splice;
                f.rendered = true;
            }
        }
    }

    fn enter(&mut self, src: &[u8], d: &Doc, i: u32) {
        let n = &d.nodes[i as usize];
        match n.kind {
            K::Quote => {
                self.cr();
                self.out.push_str("<blockquote>\n");
            }
            K::List => {
                self.cr();
                if n.ordered {
                    if n.n0 == 1 {
                        self.out.push_str("<ol>\n");
                    } else {
                        self.out.push_str("<ol start=\"");
                        self.out.push_str(&n.n0.to_string());
                        self.out.push_str("\">\n");
                    }
                } else {
                    self.out.push_str("<ul>\n");
                }
            }
            K::Item => {
                self.cr();
                self.out.push_str("<li>");
                if n.ext > 0 {
                    self.out.push_str(if n.ext == 2 {
                        "<input type=\"checkbox\" checked=\"\" disabled=\"\" /> "
                    } else {
                        "<input type=\"checkbox\" disabled=\"\" /> "
                    });
                }
            }
            K::Table => {
                self.cr();
                self.table_hook_enter();
                self.out.push_str("<table>");
            }
            K::Row => {
                self.cr();
                self.tcol = 0;
                if n.ext == 1 {
                    self.out.push_str("<thead>");
                    self.cr();
                } else if n.prev != NIL && d.nodes[n.prev as usize].kind == K::Row && d.nodes[n.prev as usize].ext == 1 {
                    self.out.push_str("<tbody>");
                    self.cr();
                }
                self.out.push_str("<tr>");
            }
            K::Cell => {
                self.cr();
                let row = &d.nodes[n.parent as usize];
                let table = &d.nodes[row.parent as usize];
                self.out.push_str(if row.ext == 1 { "<th" } else { "<td" });
                match d.aligns[table.n1 as usize + self.tcol as usize] {
                    b'l' => self.out.push_str(" align=\"left\""),
                    b'c' => self.out.push_str(" align=\"center\""),
                    b'r' => self.out.push_str(" align=\"right\""),
                    _ => {}
                }
                self.out.push('>');
                self.tcol += 1;
                if n.l0 < n.l1 {
                    let l = d.lines[n.l0 as usize];
                    let cell = line_text(src, &l);
                    if cell.contains(&b'|') {
                        let mut text = std::mem::take(&mut self.normbuf);
                        text.clear();
                        let mut k = 0;
                        while k < cell.len() {
                            if cell[k] == b'\\' && cell.get(k + 1) == Some(&b'|') {
                                k += 1;
                            }
                            text.push(cell[k]);
                            k += 1;
                        }
                        self.inline(&text);
                        self.normbuf = text;
                    } else {
                        self.inline(cell);
                    }
                }
                self.out.push_str(if row.ext == 1 { "</th>" } else { "</td>" });
            }
            K::FnDef => self.render_footnote_def(src, d, n, i),
            K::Para => {
                let tight = {
                    let p = &d.nodes[n.parent as usize];
                    p.parent != NIL && {
                        let g = &d.nodes[p.parent as usize];
                        g.kind == K::List && g.tight
                    }
                };
                if !tight {
                    self.cr();
                    self.out.push_str("<p>");
                }
                self.leaf_inline(src, d, n);
                if !tight {
                    self.out.push_str("</p>\n");
                }
            }
            K::Heading => {
                self.cr();
                if self.heading_hook(src, d, n) {
                    return;
                }
                self.out.push_str("<h");
                self.out.push((b'0' + n.n0 as u8) as char);
                self.out.push('>');
                self.leaf_inline(src, d, n);
                self.out.push_str("</h");
                self.out.push((b'0' + n.n0 as u8) as char);
                self.out.push_str(">\n");
            }
            K::Thematic => {
                self.cr();
                self.out.push_str("<hr />\n");
            }
            K::Code => {
                if !self.code_hook(src, d, n) {
                    self.code_block(src, d, n);
                }
            }
            K::Html => {
                self.cr();
                if self.opt.safe {
                    self.out.push_str("<!-- raw HTML omitted -->\n");
                    return;
                }
                if self.html_block_hook(src, d, n) {
                    return;
                }
                for l in &d.lines[n.l0 as usize..n.l1 as usize] {
                    for _ in 0..l.pad {
                        self.out.push(' ');
                    }
                    // SAFETY: the input is a &str and a line ends at a newline
                    self.out.push_str(unsafe { std::str::from_utf8_unchecked(line_text(src, l)) });
                    self.out.push('\n');
                }
            }
            K::Root => {}
        }
    }

    fn exit(&mut self, d: &Doc, i: u32) {
        match d.nodes[i as usize].kind {
            K::Quote => {
                self.cr();
                self.out.push_str("</blockquote>\n");
            }
            K::List => self.out.push_str(if d.nodes[i as usize].ordered { "</ol>\n" } else { "</ul>\n" }),
            K::Item => self.out.push_str("</li>\n"),
            K::Row => {
                self.cr();
                self.out.push_str("</tr>");
                if d.nodes[i as usize].ext == 1 {
                    self.cr();
                    self.out.push_str("</thead>");
                }
            }
            K::Table => {
                let last = &d.nodes[d.nodes[i as usize].last_child as usize];
                if last.ext != 1 {
                    self.cr();
                    self.out.push_str("</tbody>");
                    self.cr();
                }
                self.cr();
                self.out.push_str("</table>");
                self.cr();
                self.table_hook_exit();
            }
            _ => {}
        }
    }

    /// a heading through the hooks: the content is rendered first, the hook edits the tag, and the
    /// tag is written around it
    #[cfg(feature = "hooks")]
    #[inline(always)]
    fn heading_hook(&mut self, src: &[u8], d: &Doc, n: &Node) -> bool {
        if !self.hook_wants.has(crate::hooks::Wants::HEADING) {
            return false;
        }
        self.heading_hook_run(src, d, n)
    }

    #[cfg(feature = "hooks")]
    #[inline(never)]
    fn heading_hook_run(&mut self, src: &[u8], d: &Doc, n: &Node) -> bool {
        use crate::hooks::{Heading, HeadingEdit};
        if self.hooks.is_none() {
            return false;
        }
        let budget = self.ref_budget;
        // the content first, with the hooks still in place: a link or an image inside the heading
        // meets its own hook while it is rendered
        let mut buf = std::mem::take(&mut self.hook_buf);
        buf.clear();
        let saved = std::mem::replace(&mut self.out, buf);
        self.leaf_inline(src, d, n);
        let inner = std::mem::replace(&mut self.out, saved);
        let Some(hk) = self.hooks.take() else { return false };
        let mut edit = HeadingEdit::default();
        {
            // reading the text resolves the same references again: from the same budget, and for free
            let mut tf = || {
                let left = std::mem::replace(&mut self.ref_budget, budget);
                let text = self.heading_text(src, d, n);
                self.ref_budget = left;
                text
            };
            let mut h = Heading { level: n.n0 as u8, inner: &inner, edit: &mut edit, text: crate::hooks::Lazy::new(&mut tf) };
            hk.heading(&mut h);
        }
        self.hooks = Some(hk);
        let lvl = (b'0' + n.n0 as u8) as char;
        self.out.push_str("<h");
        self.out.push(lvl);
        if let Some(id) = &edit.id {
            self.out.push_str(" id=\"");
            escape_html_to(id.as_bytes(), &mut self.out, Esc::Raw);
            self.out.push('"');
        }
        if !edit.classes.is_empty() {
            self.out.push_str(" class=\"");
            escape_html_to(edit.classes.join(" ").as_bytes(), &mut self.out, Esc::Raw);
            self.out.push('"');
        }
        crate::hooks::push_attrs(&mut self.out, &edit.attrs);
        self.out.push('>');
        self.out.push_str(&edit.before);
        self.out.push_str(edit.inner.as_deref().unwrap_or(&inner));
        self.out.push_str(&edit.after);
        self.out.push_str("</h");
        self.out.push(lvl);
        self.out.push_str(">\n");
        self.hook_buf = inner;
        true
    }

    #[cfg(not(feature = "hooks"))]
    #[inline(always)]
    fn heading_hook(&mut self, _src: &[u8], _d: &Doc, _n: &Node) -> bool {
        false
    }

    /// the plain text of a heading, for the hook that asks for it
    #[cfg(feature = "hooks")]
    fn heading_text(&mut self, src: &[u8], d: &Doc, n: &Node) -> String {
        let mut buf = Vec::new();
        for (k, l) in d.lines[n.l0 as usize..n.l1 as usize].iter().enumerate() {
            if k > 0 {
                buf.push(b'\n');
            }
            buf.extend_from_slice(line_text(src, l));
        }
        self.plain_text(buf.trim_ascii_end())
    }

    /// a code block through the hook: true if the hook wrote it
    #[cfg(feature = "hooks")]
    #[inline(always)]
    fn code_hook(&mut self, src: &[u8], d: &Doc, n: &Node) -> bool {
        if !self.hook_wants.has(crate::hooks::Wants::CODE) {
            return false;
        }
        self.code_hook_run(src, d, n)
    }

    #[cfg(feature = "hooks")]
    #[inline(never)]
    fn code_hook_run(&mut self, src: &[u8], d: &Doc, n: &Node) -> bool {
        use crate::hooks::{CodeBlock, Handled, Out};
        let Some(hk) = self.hooks.take() else { return false };
        let first = if n.fenced { n.l0 as usize + 1 } else { n.l0 as usize };
        let mut info_fn = || {
            if n.fenced && n.l0 < n.l1 {
                crate::entities::info_string(line_text(src, &d.lines[n.l0 as usize]))
            } else {
                String::new()
            }
        };
        let mut code_fn = || {
            let mut s = String::new();
            for l in &d.lines[first.min(n.l1 as usize)..n.l1 as usize] {
                for _ in 0..l.pad {
                    s.push(' ');
                }
                s.push_str(&String::from_utf8_lossy(line_text(src, l)));
                s.push('\n');
            }
            s
        };
        let mut buf = String::new();
        let handled = {
            let mut default_fn = || {
                let saved = std::mem::take(&mut self.out);
                self.code_block(src, d, n);
                std::mem::replace(&mut self.out, saved)
            };
            let mut c = CodeBlock {
                fenced: n.fenced,
                info: crate::hooks::Lazy::new(&mut info_fn),
                code: crate::hooks::Lazy::new(&mut code_fn),
                default: crate::hooks::Lazy::new(&mut default_fn),
            };
            hk.code_block(&mut c, &mut Out(&mut buf))
        };
        self.hooks = Some(hk);
        if handled == Handled::Yes {
            self.cr();
            self.out.push_str(&buf);
            return true;
        }
        false
    }

    #[cfg(not(feature = "hooks"))]
    #[inline(always)]
    fn code_hook(&mut self, _src: &[u8], _d: &Doc, _n: &Node) -> bool {
        false
    }

    /// a block of raw html through the hook: true if the hook wrote it
    #[cfg(feature = "hooks")]
    #[inline(always)]
    fn html_block_hook(&mut self, src: &[u8], d: &Doc, n: &Node) -> bool {
        if !self.hook_wants.has(crate::hooks::Wants::HTML) {
            return false;
        }
        self.html_block_hook_run(src, d, n)
    }

    #[cfg(feature = "hooks")]
    #[inline(never)]
    fn html_block_hook_run(&mut self, src: &[u8], d: &Doc, n: &Node) -> bool {
        use crate::hooks::{Handled, Out};
        let Some(hk) = self.hooks.as_deref_mut() else { return false };
        let lines = &d.lines[n.l0 as usize..n.l1 as usize];
        // the lines of a block are usually one run of the source, newline included: no copy then
        let run = match (lines.first(), lines.last()) {
            (Some(f), Some(l))
                if lines.iter().all(|x| x.pad == 0)
                    && lines.windows(2).all(|w| w[0].e + 1 == w[1].s)
                    && src.get(l.e as usize) == Some(&b'\n') =>
            {
                std::str::from_utf8(&src[f.s as usize..l.e as usize + 1]).ok()
            }
            _ => None,
        };
        let joined;
        let raw: &str = match run {
            Some(s) => s,
            None => {
                let mut s = String::new();
                for l in lines {
                    for _ in 0..l.pad {
                        s.push(' ');
                    }
                    s.push_str(&String::from_utf8_lossy(line_text(src, l)));
                    s.push('\n');
                }
                joined = s;
                &joined
            }
        };
        let mut buf = String::new();
        if hk.html_block(raw, &mut Out(&mut buf)) == Handled::Yes {
            self.out.push_str(&buf);
            return true;
        }
        false
    }

    #[cfg(not(feature = "hooks"))]
    #[inline(always)]
    fn html_block_hook(&mut self, _src: &[u8], _d: &Doc, _n: &Node) -> bool {
        false
    }

    /// markup around a table, from the hook
    #[cfg(feature = "hooks")]
    #[inline(always)]
    fn table_hook_enter(&mut self) {
        if self.hook_wants.has(crate::hooks::Wants::TABLE) {
            self.table_hook_enter_run();
        }
    }

    #[cfg(feature = "hooks")]
    #[inline(never)]
    fn table_hook_enter_run(&mut self) {
        let Some(hk) = self.hooks.as_deref_mut() else { return };
        let mut w = crate::hooks::Wrap::default();
        hk.table(&mut w);
        self.out.push_str(&w.before);
        self.table_after.push(w.after);
    }

    #[cfg(feature = "hooks")]
    #[inline(always)]
    fn table_hook_exit(&mut self) {
        if self.hook_wants.has(crate::hooks::Wants::TABLE) {
            if let Some(after) = self.table_after.pop() {
                self.out.push_str(&after);
            }
        }
    }

    #[cfg(not(feature = "hooks"))]
    #[inline(always)]
    fn table_hook_enter(&mut self) {}

    #[cfg(not(feature = "hooks"))]
    #[inline(always)]
    fn table_hook_exit(&mut self) {}

    fn leaf_inline(&mut self, src: &[u8], d: &Doc, n: &Node) {
        let ls = &d.lines[n.l0 as usize..n.l1 as usize];
        if ls.len() == 1 && n.ext != 1 {
            let l = ls[0];
            let t = line_text(src, &l).trim_ascii_end();
            self.inline(t);
            return;
        }
        // lines that follow each other in the source with nothing but the
        // newline between them (no container prefix, no indentation) are
        // already joined there: the span is the source itself, no copy
        if n.ext != 1 && !ls.is_empty() && ls.windows(2).all(|w| w[1].s == w[0].e + 1 && src[w[0].e as usize] == b'\n') {
            let t = src[ls[0].s as usize..ls[ls.len() - 1].e as usize].trim_ascii_end();
            self.inline(t);
            return;
        }
        let mut buf = std::mem::take(&mut self.scratch);
        buf.clear();
        for (k, l) in ls.iter().enumerate() {
            if k > 0 {
                buf.push(b'\n');
            }
            buf.extend_from_slice(line_text(src, l));
        }
        let t = buf.trim_ascii_end();
        if n.kind == K::Para && n.ext == 1 {
            // the lines cut off above a table header lose their escaped pipes
            let mut un = Vec::with_capacity(t.len());
            let mut k = 0;
            while k < t.len() {
                if t[k] == b'\\' && t.get(k + 1) == Some(&b'|') {
                    k += 1;
                }
                un.push(t[k]);
                k += 1;
            }
            self.inline(&un);
        } else {
            self.inline(t);
        }
        self.scratch = buf;
    }

    /// the class of a fenced block with the info string word `word`, if it has one
    fn info_class(&mut self, word: &[u8]) {
        if !word.is_empty() {
            self.out.push_str(" class=\"language-");
            escape_html_to(word, &mut self.out, Esc::Raw);
            self.out.push('"');
        }
    }

    fn code_block(&mut self, src: &[u8], d: &Doc, n: &Node) {
        self.cr();
        self.out.push_str("<pre><code");
        let mut first = n.l0 as usize;
        if n.fenced {
            if n.l0 < n.l1 {
                let l = d.lines[first];
                let raw = line_text(src, &l);
                let is_ws = |b: &u8| b.is_ascii_whitespace() || *b == 0x0b;
                if inline::simd_find(raw, 0, *b"&\\") == raw.len() {
                    // nothing to decode or strip, as in nearly every info string: the first word is
                    // in the source as it is
                    let a = raw.iter().position(|b| !is_ws(b)).unwrap_or(raw.len());
                    let word = &raw[a..];
                    let word = &word[..word.iter().position(is_ws).unwrap_or(word.len())];
                    self.info_class(word);
                } else {
                    // cmark's order: decode character references, trim, strip backslash escapes, and only
                    // then take the first word, so `a&#32;b` is the word `a`
                    let mut dec = std::mem::take(&mut self.scratch);
                    dec.clear();
                    let mut k = 0;
                    while k < raw.len() {
                        if raw[k] == b'&' {
                            if let Some((used, d)) = entities::try_entity(&raw[k..]) {
                                dec.extend_from_slice(d.bytes());
                                k += used;
                                continue;
                            }
                        }
                        dec.push(raw[k]);
                        k += 1;
                    }
                    let mut info = std::mem::take(&mut self.normbuf);
                    info.clear();
                    let a = dec.iter().position(|b| !is_ws(b)).unwrap_or(dec.len());
                    let z = dec.iter().rposition(|b| !is_ws(b)).map_or(a, |p| p + 1);
                    refs::unescape_into(&dec[a..z], &mut info);
                    let end = info.iter().position(is_ws).unwrap_or(info.len());
                    self.info_class(&info[..end]);
                    self.scratch = dec;
                    self.normbuf = info;
                }
            }
            first += 1;
        }
        self.out.push('>');
        // code lines are short (the spec's average 16 bytes), so one escape call per line
        // costs more than the escaping. lines that follow each other in the source with
        // nothing taken off (no pad, no indent or container prefix cut) are one slice
        // there, newlines included, and the newlines pass through escaping as they are
        let lines = &d.lines[first.min(n.l1 as usize)..n.l1 as usize];
        let mut k = 0;
        while k < lines.len() {
            let l = &lines[k];
            for _ in 0..l.pad {
                self.out.push(' ');
            }
            let mut e = k;
            while e + 1 < lines.len() && lines[e + 1].pad == 0 && lines[e + 1].s == lines[e].e + 1 {
                e += 1;
            }
            let (s, end) = (l.s as usize, lines[e].e as usize);
            debug_assert!(lines[k..e].iter().all(|x| src[x.e as usize] == b'\n'));
            if e == k {
                escape_html_to(line_text(src, l), &mut self.out, Esc::Raw);
            } else {
                escape_html_to(&src[s..end], &mut self.out, Esc::Raw);
            }
            self.out.push('\n');
            k = e + 1;
        }
        self.out.push_str("</code></pre>\n");
    }
}

/// the text of one block line. every consumer of these bytes treats them as UTF-8 (the inline pass
/// and the html writers skip the check), so a range that starts or ends inside a character is a
/// bug in the block parser: a debug build says so here instead of emitting invalid output
#[inline]
fn line_text<'a>(src: &'a [u8], l: &Line) -> &'a [u8] {
    let (s, e) = (l.s as usize, l.e as usize);
    debug_assert!(s >= src.len() || src[s] & 0xC0 != 0x80, "line starts inside a character");
    debug_assert!(e >= src.len() || src[e] & 0xC0 != 0x80, "line ends inside a character");
    &src[s..e]
}

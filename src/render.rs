//! html output from the block tree

use super::doc::*;
use super::*;

impl Converter<'_> {
    pub(crate) fn render_doc(&mut self, src: &[u8], d: &Doc) {
        let mut i = d.nodes[ROOT as usize].first_child;
        if i == NIL {
            return;
        }
        'outer: loop {
            self.enter(src, d, i);
            let n = &d.nodes[i as usize];
            if matches!(n.kind, K::Quote | K::List | K::Item) && n.first_child != NIL {
                i = n.first_child;
                continue;
            }
            loop {
                if matches!(d.nodes[i as usize].kind, K::Quote | K::List | K::Item) {
                    self.exit(d, i);
                }
                let n = &d.nodes[i as usize];
                if n.next != NIL {
                    i = n.next;
                    continue 'outer;
                }
                i = n.parent;
                if i == ROOT {
                    break 'outer;
                }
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
            }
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
            K::Code => self.code_block(src, d, n),
            K::Html => {
                self.cr();
                if self.opt.safe {
                    self.out.push_str("<!-- raw HTML omitted -->\n");
                    return;
                }
                for l in &d.lines[n.l0 as usize..n.l1 as usize] {
                    for _ in 0..l.pad {
                        self.out.push(' ');
                    }
                    // SAFETY: the input is a &str and a line ends at a newline
                    self.out.push_str(unsafe { std::str::from_utf8_unchecked(&src[l.s as usize..l.e as usize]) });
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
            _ => {}
        }
    }

    fn leaf_inline(&mut self, src: &[u8], d: &Doc, n: &Node) {
        let ls = &d.lines[n.l0 as usize..n.l1 as usize];
        if ls.len() == 1 {
            let l = ls[0];
            let t = src[l.s as usize..l.e as usize].trim_ascii_end();
            self.inline(t);
            return;
        }
        let mut buf = std::mem::take(&mut self.scratch);
        buf.clear();
        for (k, l) in ls.iter().enumerate() {
            if k > 0 {
                buf.push(b'\n');
            }
            buf.extend_from_slice(&src[l.s as usize..l.e as usize]);
        }
        let t = buf.trim_ascii_end();
        self.inline(t);
        self.scratch = buf;
    }

    fn code_block(&mut self, src: &[u8], d: &Doc, n: &Node) {
        self.cr();
        self.out.push_str("<pre><code");
        let mut first = n.l0 as usize;
        if n.fenced {
            if n.l0 < n.l1 {
                let l = d.lines[first];
                let info = src[l.s as usize..l.e as usize].trim_ascii();
                let lang = info.iter().position(|&b| b == b' ' || b == b'\t').map(|i| &info[..i]).unwrap_or(info);
                if !lang.is_empty() {
                    self.normbuf.clear();
                    refs::unescape_into(lang, &mut self.normbuf);
                    self.out.push_str(" class=\"language-");
                    escape_html_to(&self.normbuf, &mut self.out, Esc::Entities);
                    self.out.push('"');
                }
            }
            first += 1;
        }
        self.out.push('>');
        for l in &d.lines[first.min(n.l1 as usize)..n.l1 as usize] {
            for _ in 0..l.pad {
                self.out.push(' ');
            }
            escape_html_to(&src[l.s as usize..l.e as usize], &mut self.out, Esc::Raw);
            self.out.push('\n');
        }
        self.out.push_str("</code></pre>\n");
    }
}

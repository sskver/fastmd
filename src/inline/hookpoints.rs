//! what the hooks need from the inline stage: plain text for the contexts, and the calls at links
//! and images. a build without the `hooks` feature gets stubs that do nothing, so the writer has no
//! cfg of its own

use super::*;
use crate::hooks::{HeadingEdit, ImageEdit, LinkEdit};

/// `b` with character references decoded, appended to `out`
pub(crate) fn push_decoded(out: &mut String, b: &[u8]) {
    let mut from = 0;
    let mut k = 0;
    while k < b.len() {
        if b[k] == b'&' {
            if let Some((used, d)) = try_entity(&b[k..]) {
                out.push_str(&String::from_utf8_lossy(&b[from..k]));
                out.push_str(&String::from_utf8_lossy(d.bytes()));
                k += used;
                from = k;
                continue;
            }
        }
        k += 1;
    }
    out.push_str(&String::from_utf8_lossy(&b[from..]));
}

/// the plain text of the nodes `lo..hi`: what is left when the markup is taken away. `html` keeps raw
/// html, which cmark does in the alt of an image
#[cfg_attr(not(feature = "hooks"), allow(dead_code))]
pub(super) fn plain_nodes(t: &[u8], nodes: &[N], lo: usize, hi: usize, html: bool, out: &mut String) {
    for nd in &nodes[lo..hi] {
        let (s, e) = (nd.s as usize, nd.e as usize);
        match nd.k {
            Kind::Text => push_decoded(out, &t[s..e]),
            Kind::Esc => out.push(nd.c as char),
            Kind::Delim => {
                let rep = if nd.c != b'~' || nd.flags & F_ONE != 0 { nd.n } else { nd.n * 2 };
                for _ in 0..rep {
                    out.push(nd.c as char);
                }
            }
            Kind::Open => out.push_str(if nd.n == 1 { "![" } else { "[" }),
            Kind::Code => out.push_str(&String::from_utf8_lossy(&t[s..e]).replace('\n', " ")),
            Kind::Html if !html => {}
            Kind::Html | Kind::Autolink | Kind::Bare => out.push_str(&String::from_utf8_lossy(&t[s..e])),
            Kind::Soft | Kind::Br => out.push(' '),
            // a link or image contributes its children, which sit in this same range
            Kind::Link | Kind::Image | Kind::FnRef => {}
        }
    }
}

#[cfg(feature = "hooks")]
impl Converter<'_> {
    /// the plain text of an inline span
    pub(crate) fn plain_text(&mut self, t: &[u8]) -> String {
        let mut out = String::new();
        if is_plain(t) {
            push_decoded(&mut out, t);
            return out;
        }
        let mut nodes = std::mem::take(&mut self.nodebuf);
        nodes.clear();
        let mut c3 = std::mem::take(&mut self.c3buf);
        c3.reset();
        // a footnote reference numbers itself when it is scanned: this second read of the text must
        // not number it again
        if let Some(f) = &mut self.fns {
            f.reading = true;
        }
        let saw_emph = self.scan_into::<false>(t, &mut nodes, &mut c3);
        if let Some(f) = &mut self.fns {
            f.reading = false;
        }
        self.c3buf = c3;
        let nlen = nodes.len();
        let mut ms = std::mem::take(&mut self.matchbuf);
        ms.clear();
        if saw_emph {
            process_emphasis(&mut nodes, 0, nlen, &mut ms, 0);
        }
        plain_nodes(t, &nodes, 0, nlen, false, &mut out);
        self.matchbuf = ms;
        // the scan took payload boxes for the links it resolved: give them back
        recycle(&mut nodes, 0, nlen, &mut self.paypool, &mut self.spanstack);
        self.nodebuf = nodes;
        out
    }

    /// the link hook, for a resolved link: `lo..hi` are its label nodes
    #[inline(always)]
    pub(super) fn link_hook(&mut self, p: &Pay, t: &[u8], nodes: &[N], lo: usize, hi: usize) -> Option<LinkEdit> {
        if !self.hook_wants.has(crate::hooks::Wants::LINK) {
            return None;
        }
        self.link_hook_run(p, t, nodes, lo, hi)
    }

    #[inline(never)]
    fn link_hook_run(&mut self, p: &Pay, t: &[u8], nodes: &[N], lo: usize, hi: usize) -> Option<LinkEdit> {
        let hk = self.hooks.as_deref_mut()?;
        let mut edit = LinkEdit::default();
        let mut text = || {
            let mut s = String::new();
            plain_nodes(t, nodes, lo, hi, false, &mut s);
            s
        };
        let mut l = crate::hooks::Link {
            raw_dest: &p.dest,
            raw_title: p.title.as_deref(),
            autolink: false,
            decode_dest: true,
            edit: &mut edit,
            text: crate::hooks::Lazy::new(&mut text),
            dest_cache: Default::default(),
            title_cache: Default::default(),
        };
        hk.link(&mut l);
        if edit.is_noop() {
            return None;
        }
        Some(edit)
    }

    /// the link hook for an autolink or an extended autolink: `dest` is the whole destination
    #[inline(always)]
    pub(super) fn autolink_hook(&mut self, prefix: &str, inner: &[u8], decode_dest: bool) -> Option<LinkEdit> {
        if !self.hook_wants.has(crate::hooks::Wants::LINK) {
            return None;
        }
        self.autolink_hook_run(prefix, inner, decode_dest)
    }

    #[inline(never)]
    fn autolink_hook_run(&mut self, prefix: &str, inner: &[u8], decode_dest: bool) -> Option<LinkEdit> {
        let hk = self.hooks.as_deref_mut()?;
        let mut edit = LinkEdit::default();
        let mut dest = Vec::with_capacity(prefix.len() + inner.len());
        dest.extend_from_slice(prefix.as_bytes());
        dest.extend_from_slice(inner);
        let mut tf = || String::from_utf8_lossy(inner).into_owned();
        let mut l = crate::hooks::Link {
            raw_dest: &dest,
            raw_title: None,
            autolink: true,
            decode_dest,
            edit: &mut edit,
            text: crate::hooks::Lazy::new(&mut tf),
            dest_cache: Default::default(),
            title_cache: Default::default(),
        };
        hk.link(&mut l);
        if edit.is_noop() {
            return None;
        }
        Some(edit)
    }

    #[inline(always)]
    pub(super) fn image_hook(&mut self, p: &Pay, t: &[u8], nodes: &[N], lo: usize, hi: usize) -> Option<ImageEdit> {
        if !self.hook_wants.has(crate::hooks::Wants::IMAGE) {
            return None;
        }
        self.image_hook_run(p, t, nodes, lo, hi)
    }

    /// inline raw html through the hook: true if the hook wrote it
    #[inline(always)]
    pub(super) fn html_inline_hook(&mut self, raw: &[u8]) -> bool {
        if !self.hook_wants.has(crate::hooks::Wants::HTML) {
            return false;
        }
        self.html_inline_hook_run(raw)
    }

    #[inline(never)]
    fn html_inline_hook_run(&mut self, raw: &[u8]) -> bool {
        let Some(hk) = self.hooks.as_deref_mut() else { return false };
        let mut buf = String::new();
        let raw = String::from_utf8_lossy(raw);
        if hk.html_inline(&raw, &mut crate::hooks::Out(&mut buf)) == crate::hooks::Handled::Yes {
            self.out.push_str(&buf);
            return true;
        }
        false
    }

    #[inline(never)]
    fn image_hook_run(&mut self, p: &Pay, t: &[u8], nodes: &[N], lo: usize, hi: usize) -> Option<ImageEdit> {
        let hk = self.hooks.as_deref_mut()?;
        let mut edit = ImageEdit::default();
        let mut text = || {
            let mut s = String::new();
            plain_nodes(t, nodes, lo, hi, true, &mut s);
            s
        };
        let mut i = crate::hooks::Image {
            raw_src: &p.dest,
            raw_title: p.title.as_deref(),
            edit: &mut edit,
            alt: crate::hooks::Lazy::new(&mut text),
            src_cache: Default::default(),
            title_cache: Default::default(),
        };
        hk.image(&mut i);
        if edit.is_noop() {
            return None;
        }
        Some(edit)
    }
}

#[cfg(not(feature = "hooks"))]
impl Converter<'_> {
    #[inline(always)]
    pub(super) fn link_hook(&mut self, _p: &Pay, _t: &[u8], _nodes: &[N], _lo: usize, _hi: usize) -> Option<LinkEdit> {
        None
    }

    #[inline(always)]
    pub(super) fn autolink_hook(&mut self, _prefix: &str, _inner: &[u8], _decode: bool) -> Option<LinkEdit> {
        None
    }

    #[inline(always)]
    pub(super) fn html_inline_hook(&mut self, _raw: &[u8]) -> bool {
        false
    }

    #[inline(always)]
    pub(super) fn image_hook(&mut self, _p: &Pay, _t: &[u8], _nodes: &[N], _lo: usize, _hi: usize) -> Option<ImageEdit> {
        None
    }
}

#[allow(dead_code)]
fn _unused(_: HeadingEdit) {}

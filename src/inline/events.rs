//! the inline stage as events: the same scan and emphasis resolution as the html path, then a walk
//! over the resolved node list that produces events instead of markup. a port of `emit`, so the
//! order of the wrapper tags and the depth cap are the same


use super::*;
use crate::events::{CowStr, Event, LinkKind, Tag, TagEnd};

/// `t[s..e]` as text: a slice of the source when `own` is the source, else a copy
fn slice<'a>(own: Option<&'a [u8]>, t: &[u8], s: usize, e: usize) -> CowStr<'a> {
    if let Some(o) = own {
        // SAFETY: the inline scanner splits only at ASCII bytes of a UTF-8 source
        return CowStr::Borrowed(unsafe { std::str::from_utf8_unchecked(&o[s..e]) });
    }
    CowStr::owned(&t[s..e])
}

/// like `slice`, with character references decoded
fn decoded<'a>(own: Option<&'a [u8]>, t: &[u8], s: usize, e: usize, scratch: &mut Vec<u8>) -> CowStr<'a> {
    if t[s..e].contains(&b'&') && crate::events::decode_entities_into(&t[s..e], scratch) {
        return CowStr::owned(scratch);
    }
    slice(own, t, s, e)
}

fn owned_decoded<'a>(b: &[u8], scratch: &mut Vec<u8>) -> CowStr<'a> {
    if b.contains(&b'&') && crate::events::decode_entities_into(b, scratch) {
        return CowStr::owned(scratch);
    }
    CowStr::owned(b)
}

fn tag_of(tag: u8) -> Tag<'static> {
    match tag {
        0 => Tag::Emphasis,
        1 => Tag::Strong,
        _ => Tag::Strikethrough,
    }
}

fn tag_end(tag: u8) -> TagEnd {
    match tag {
        0 => TagEnd::Emphasis,
        1 => TagEnd::Strong,
        _ => TagEnd::Strikethrough,
    }
}

impl Converter<'_> {
    /// the events of one inline span. `own` is the span as a slice of the source when it is one,
    /// so text can borrow from it; `tmp` is the span otherwise
    pub(crate) fn inline_events<'a>(&mut self, own: Option<&'a [u8]>, tmp: &[u8], out: &mut Vec<Event<'a>>) {
        let t = own.unwrap_or(tmp);
        if t.is_empty() {
            return;
        }
        let plain = is_plain(t);
        if plain {
            out.push(Event::Text(decoded(own, t, 0, t.len(), &mut self.evbuf)));
            return;
        }
        let mut nodes = std::mem::take(&mut self.nodebuf);
        nodes.clear();
        let mut c3 = std::mem::take(&mut self.c3buf);
        c3.reset();
        let saw_emph = self.scan_into::<false>(t, &mut nodes, &mut c3);
        self.c3buf = c3;
        let nlen = nodes.len();
        let mut ms = std::mem::take(&mut self.matchbuf);
        ms.clear();
        if saw_emph {
            process_emphasis(&mut nodes, 0, nlen, &mut ms, 0);
        }
        self.ev_walk(own, t, &mut nodes, &ms, nlen, out);
        self.matchbuf = ms;
        self.nodebuf = nodes;
    }

    /// the children of a link or an image are walked in place, with the ends still due on a stack of
    /// our own: images nest without a limit, and a call per level would overflow the real one
    fn ev_walk<'a>(
        &mut self,
        own: Option<&'a [u8]>,
        t: &[u8],
        nodes: &mut [N],
        ms: &[M],
        hi: usize,
        out: &mut Vec<Event<'a>>,
    ) {
        let mut i = 0;
        let mut p = 0usize;
        // (index past the last child, is it a link) of every link and image `i` is inside
        let mut open: Vec<(usize, bool)> = Vec::new();
        let mut images = 0usize;
        loop {
            while let Some(&(ce, is_link)) = open.last() {
                if ce > i {
                    break;
                }
                open.pop();
                images -= usize::from(!is_link);
                out.push(Event::End(if is_link { TagEnd::Link } else { TagEnd::Image }));
            }
            if i >= hi {
                break;
            }
            if nodes[i].k == Kind::Delim && nodes[i].flags & F_SPAN != 0 {
                while p < ms.len() && ms[p].ci < i as u32 {
                    p += 1;
                }
                while p < ms.len() && ms[p].ci == i as u32 {
                    out.push(Event::End(tag_end(ms[p].tag)));
                    p += 1;
                }
            }
            let nd = &mut nodes[i];
            match nd.k {
                Kind::Text => out.push(Event::Text(decoded(own, t, nd.s as usize, nd.e as usize, &mut self.evbuf))),
                Kind::Esc => out.push(Event::Text(slice(own, t, nd.s as usize, nd.e as usize))),
                Kind::Open => {
                    out.push(Event::Text(CowStr::Borrowed(if nd.n == 1 { "![" } else { "[" })));
                }
                Kind::Delim => {
                    let rep = if nd.c != b'~' || nd.flags & F_ONE != 0 { nd.n } else { nd.n * 2 };
                    if rep > 0 {
                        const RUN: &str = "****************";
                        let run = match nd.c {
                            b'*' if rep as usize <= RUN.len() => CowStr::Borrowed(&RUN[..rep as usize]),
                            b'_' if rep as usize <= RUN.len() => CowStr::Borrowed(&"________________"[..rep as usize]),
                            b'~' if rep as usize <= RUN.len() => CowStr::Borrowed(&"~~~~~~~~~~~~~~~~"[..rep as usize]),
                            c => CowStr::from((c as char).to_string().repeat(rep as usize)),
                        };
                        out.push(Event::Text(run));
                    }
                }
                Kind::Code => {
                    let (s, e) = (nd.s as usize, nd.e as usize);
                    let c = &t[s..e];
                    if c.contains(&b'\n') {
                        self.evbuf.clear();
                        self.evbuf.extend(c.iter().map(|&b| if b == b'\n' { b' ' } else { b }));
                        out.push(Event::Code(CowStr::owned(&self.evbuf)));
                    } else {
                        out.push(Event::Code(slice(own, t, s, e)));
                    }
                }
                Kind::Html => {
                    // safe mode omits raw html, except inside an image: its alt is plain escaped text there, as in cmark
                    if self.opt.safe && images == 0 {
                        out.push(Event::InlineHtml(CowStr::Borrowed("<!-- raw HTML omitted -->")));
                    } else {
                        out.push(Event::InlineHtml(slice(own, t, nd.s as usize, nd.e as usize)));
                    }
                }
                Kind::Autolink => {
                    let (s, e) = (nd.s as usize, nd.e as usize);
                    let inner = &t[s..e];
                    let email = !has_uri_scheme(inner);
                    let dest = owned_decoded(inner, &mut self.evbuf);
                    let dest = if self.opt.safe && is_dangerous_url(dest.as_bytes()) { CowStr::Borrowed("") } else { dest };
                    out.push(Event::Start(Tag::Link {
                        kind: if email { LinkKind::Email } else { LinkKind::Autolink },
                        dest,
                        title: CowStr::Borrowed(""),
                    }));
                    out.push(Event::Text(slice(own, t, s, e)));
                    out.push(Event::End(TagEnd::Link));
                }
                Kind::Link | Kind::Image => {
                    let is_link = nd.k == Kind::Link;
                    if is_link && open.len() >= crate::MAX_DEPTH as usize {
                        i += 1;
                        continue;
                    }
                    let ce = nd.e as usize;
                    let p = nd.pay.take().unwrap();
                    let dest = owned_decoded(&p.dest, &mut self.evbuf);
                    let dest = if self.opt.safe && is_dangerous_url(dest.as_bytes()) { CowStr::Borrowed("") } else { dest };
                    let title: CowStr<'a> = match &p.title {
                        Some(ti) => owned_decoded(ti, &mut self.evbuf),
                        None => CowStr::Borrowed(""),
                    };
                    if is_link {
                        out.push(Event::Start(Tag::Link { kind: LinkKind::Inline, dest, title }));
                    } else {
                        out.push(Event::Start(Tag::Image { dest, title }));
                    }
                    self.reclaim(p);
                    open.push((ce, is_link));
                    images += usize::from(!is_link);
                    i += 1;
                    continue;
                }
                Kind::Bare => {}
                Kind::Soft => out.push(Event::SoftBreak),
                Kind::Br => out.push(Event::HardBreak),
                Kind::FnRef => {
                    let p = nd.pay.take().unwrap();
                    let label = &t[nd.s as usize + 2..nd.e as usize - 1];
                    out.push(Event::FootnoteReference(CowStr::owned(label)));
                    self.reclaim(p);
                }
            }
            if nodes[i].k == Kind::Delim {
                let mut k = nodes[i].e;
                while k != NO_NEXT {
                    let m = &ms[k as usize];
                    out.push(Event::Start(tag_of(m.tag)));
                    k = m.next;
                }
            }
            i += 1;
        }
    }
}

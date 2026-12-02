//! the inline stage as events: the same scan and emphasis resolution as the html path, then a walk
//! over the resolved node list that produces events instead of markup. a port of `emit`, so the
//! order of the wrapper tags and the depth cap are the same

use std::borrow::Cow;

use super::*;
use crate::events::{Event, LinkKind, Tag, TagEnd};

/// `t[s..e]` as text: a slice of the source when `own` is the source, else a copy
fn slice<'a>(own: Option<&'a [u8]>, t: &[u8], s: usize, e: usize) -> Cow<'a, str> {
    if let Some(o) = own {
        // SAFETY: the inline scanner splits only at ASCII bytes of a UTF-8 source
        return Cow::Borrowed(unsafe { std::str::from_utf8_unchecked(&o[s..e]) });
    }
    Cow::Owned(String::from_utf8_lossy(&t[s..e]).into_owned())
}

/// like `slice`, with character references decoded
fn decoded<'a>(own: Option<&'a [u8]>, t: &[u8], s: usize, e: usize) -> Cow<'a, str> {
    match crate::events::decode_entities(&t[s..e]) {
        Some(v) => Cow::Owned(String::from_utf8_lossy(&v).into_owned()),
        None => slice(own, t, s, e),
    }
}

fn owned_decoded<'a>(b: &[u8]) -> Cow<'a, str> {
    match crate::events::decode_entities(b) {
        Some(v) => Cow::Owned(String::from_utf8_lossy(&v).into_owned()),
        None => Cow::Owned(String::from_utf8_lossy(b).into_owned()),
    }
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

impl Converter {
    /// the events of one inline span. `own` is the span as a slice of the source when it is one,
    /// so text can borrow from it; `tmp` is the span otherwise
    pub(crate) fn inline_events<'a>(&mut self, own: Option<&'a [u8]>, tmp: &[u8], out: &mut Vec<Event<'a>>) {
        let t = own.unwrap_or(tmp);
        if t.is_empty() {
            return;
        }
        let plain = simd_find(t, 0, INLINE_SET) == t.len() && !has_trailing_space_nl(t);
        if plain {
            out.push(Event::Text(decoded(own, t, 0, t.len())));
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
        self.ev_walk(own, t, &mut nodes, &ms, 0, nlen, 0, out);
        self.matchbuf = ms;
        self.nodebuf = nodes;
    }

    #[allow(clippy::too_many_arguments)]
    fn ev_walk<'a>(
        &mut self,
        own: Option<&'a [u8]>,
        t: &[u8],
        nodes: &mut [N],
        ms: &[M],
        lo: usize,
        hi: usize,
        depth: u32,
        out: &mut Vec<Event<'a>>,
    ) {
        let mut i = lo;
        let mut p = 0usize;
        while i < hi {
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
                Kind::Text => out.push(Event::Text(decoded(own, t, nd.s as usize, nd.e as usize))),
                Kind::Esc => out.push(Event::Text(slice(own, t, nd.s as usize, nd.e as usize))),
                Kind::Open => {
                    out.push(Event::Text(Cow::Borrowed(if nd.n == 1 { "![" } else { "[" })));
                }
                Kind::Delim => {
                    let rep = if nd.c != b'~' || nd.flags & F_ONE != 0 { nd.n } else { nd.n * 2 };
                    if rep > 0 {
                        const RUN: &str = "****************";
                        let run = match nd.c {
                            b'*' if rep as usize <= RUN.len() => Cow::Borrowed(&RUN[..rep as usize]),
                            b'_' if rep as usize <= RUN.len() => Cow::Borrowed(&"________________"[..rep as usize]),
                            b'~' if rep as usize <= RUN.len() => Cow::Borrowed(&"~~~~~~~~~~~~~~~~"[..rep as usize]),
                            c => Cow::Owned((c as char).to_string().repeat(rep as usize)),
                        };
                        out.push(Event::Text(run));
                    }
                }
                Kind::Code => {
                    let (s, e) = (nd.s as usize, nd.e as usize);
                    let c = &t[s..e];
                    if c.contains(&b'\n') {
                        let v: Vec<u8> = c.iter().map(|&b| if b == b'\n' { b' ' } else { b }).collect();
                        out.push(Event::Code(Cow::Owned(String::from_utf8_lossy(&v).into_owned())));
                    } else {
                        out.push(Event::Code(slice(own, t, s, e)));
                    }
                }
                Kind::Html => out.push(Event::InlineHtml(slice(own, t, nd.s as usize, nd.e as usize))),
                Kind::Autolink => {
                    let (s, e) = (nd.s as usize, nd.e as usize);
                    let inner = &t[s..e];
                    let email = !has_uri_scheme(inner);
                    let dest = owned_decoded(inner);
                    out.push(Event::Start(Tag::Link {
                        kind: if email { LinkKind::Email } else { LinkKind::Autolink },
                        dest,
                        title: Cow::Borrowed(""),
                    }));
                    out.push(Event::Text(slice(own, t, s, e)));
                    out.push(Event::End(TagEnd::Link));
                }
                Kind::Link | Kind::Image => {
                    let is_link = nd.k == Kind::Link;
                    if is_link && depth >= crate::MAX_DEPTH {
                        i += 1;
                        continue;
                    }
                    let ce = nd.e as usize;
                    let p = nd.pay.take().unwrap();
                    let dest = owned_decoded(&p.dest);
                    let title: Cow<'a, str> = match &p.title {
                        Some(ti) => owned_decoded(ti),
                        None => Cow::Borrowed(""),
                    };
                    if is_link {
                        out.push(Event::Start(Tag::Link { kind: LinkKind::Inline, dest, title }));
                    } else {
                        out.push(Event::Start(Tag::Image { dest, title }));
                    }
                    self.ev_walk(own, t, &mut *nodes, ms, i + 1, ce, depth + 1, out);
                    out.push(Event::End(if is_link { TagEnd::Link } else { TagEnd::Image }));
                    self.reclaim(p);
                    i = ce;
                    continue;
                }
                Kind::Bare => {}
                Kind::Soft => out.push(Event::SoftBreak),
                Kind::Br => out.push(Event::HardBreak),
                Kind::FnRef => {
                    let p = nd.pay.take().unwrap();
                    let label = &t[nd.s as usize + 2..nd.e as usize - 1];
                    out.push(Event::FootnoteReference(Cow::Owned(String::from_utf8_lossy(label).into_owned())));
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

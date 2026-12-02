//! the same job three ways, streamed (only a heading is ever buffered): through hooks, through a
//! rewrite of fastmd's event stream, and through a rewrite of pulldown-cmark's. the job: give every
//! heading an id made from its text, and prefix relative link destinations with /blog

use fastmd::events::{push_html, Event, Parser, Tag, TagEnd};
use fastmd::hooks::{to_html_with, Heading, Hooks, Link, Wants};
use fastmd::Options;
use std::time::Instant;

fn slug(text: &str) -> String {
    let mut s = String::new();
    for c in text.chars() {
        if c.is_alphanumeric() {
            s.extend(c.to_lowercase());
        } else if !s.ends_with('-') {
            s.push('-');
        }
    }
    s.trim_matches('-').to_string()
}

struct Job;
impl Hooks for Job {
    fn wants(&self) -> Wants {
        Wants::HEADING | Wants::LINK
    }
    fn heading(&mut self, h: &mut Heading<'_>) {
        let id = slug(h.text());
        h.set_id(id);
    }
    fn link(&mut self, l: &mut Link<'_>) {
        if l.dest().starts_with('/') {
            let d = format!("/blog{}", l.dest());
            l.set_dest(d);
        }
    }
}

/// every point asked for, nothing changed: the cost of the machinery itself
struct Quiet;
impl Hooks for Quiet {}

/// no point asked for
struct Nothing;
impl Hooks for Nothing {
    fn wants(&self) -> Wants {
        Wants::NONE
    }
}

fn best<F: FnMut() -> usize>(mut f: F) -> f64 {
    let mut b = f64::MAX;
    for _ in 0..7 {
        let t = Instant::now();
        let mut n = 0;
        for _ in 0..200 {
            n += f();
        }
        std::hint::black_box(n);
        b = b.min(t.elapsed().as_secs_f64() / 200.0 * 1e6);
    }
    b
}

/// the same job, streamed: only a heading's own events are buffered, nothing else is collected
fn lazy_events(src: &str, opt: Options) -> String {
    use std::collections::VecDeque;
    let mut it = Parser::new_ext(src, opt);
    let mut pending: VecDeque<Event> = VecDeque::new();
    let stream = std::iter::from_fn(|| {
        if let Some(e) = pending.pop_front() {
            return Some(e);
        }
        match it.next()? {
            Event::Start(Tag::Heading(level)) => {
                let mut inner = Vec::new();
                let mut text = String::new();
                for e in it.by_ref() {
                    if matches!(e, Event::End(TagEnd::Heading(_))) {
                        break;
                    }
                    if let Event::Text(t) | Event::Code(t) = &e {
                        text.push_str(t);
                    } else if matches!(e, Event::SoftBreak | Event::HardBreak) {
                        text.push(' ');
                    }
                    inner.push(e);
                }
                pending.extend(inner);
                pending.push_back(Event::Html(format!("</h{level}>\n").into()));
                Some(Event::Html(format!("<h{level} id=\"{}\">", slug(&text)).into()))
            }
            Event::Start(Tag::Link { kind, dest, title }) => {
                let dest = if dest.starts_with('/') { format!("/blog{dest}").into() } else { dest };
                Some(Event::Start(Tag::Link { kind, dest, title }))
            }
            e => Some(e),
        }
    });
    let mut s = String::new();
    push_html(&mut s, stream);
    s
}

fn lazy_pulldown(src: &str) -> String {
    use pulldown_cmark::{CowStr, Event as PE, Parser as PP, Tag as PT, TagEnd as PTE};
    use std::collections::VecDeque;
    let mut it = PP::new(src);
    let mut pending: VecDeque<PE> = VecDeque::new();
    let stream = std::iter::from_fn(|| {
        if let Some(e) = pending.pop_front() {
            return Some(e);
        }
        match it.next()? {
            PE::Start(PT::Heading { level, classes, attrs, .. }) => {
                let mut inner = Vec::new();
                let mut text = String::new();
                for e in it.by_ref() {
                    if matches!(e, PE::End(PTE::Heading(_))) {
                        break;
                    }
                    match &e {
                        PE::Text(t) | PE::Code(t) => text.push_str(t),
                        PE::SoftBreak | PE::HardBreak => text.push(' '),
                        _ => {}
                    }
                    inner.push(e);
                }
                pending.extend(inner);
                pending.push_back(PE::End(PTE::Heading(level)));
                Some(PE::Start(PT::Heading { level, id: Some(CowStr::from(slug(&text))), classes, attrs }))
            }
            PE::Start(PT::Link { link_type, dest_url, title, id }) => {
                let dest_url = if dest_url.starts_with('/') { CowStr::from(format!("/blog{dest_url}")) } else { dest_url };
                Some(PE::Start(PT::Link { link_type, dest_url, title, id }))
            }
            e => Some(e),
        }
    });
    let mut s = String::new();
    pulldown_cmark::html::push_html(&mut s, stream);
    s
}

fn main() {
    per_point();
    let opt = Options::default();
    println!("--- the job streamed (only a heading is buffered), best of 7, us");
    for (name, src) in [("posts", include_str!("../corpus/posts.md")), ("readme", include_str!("../corpus/readme.md")), ("spec", include_str!("../corpus/spec-0.31.2.txt"))] {
        let pd = best(|| lazy_pulldown(std::hint::black_box(src)).len());
        let ev = best(|| lazy_events(std::hint::black_box(src), opt).len());
        let hk = best(|| to_html_with(std::hint::black_box(src), &opt, &mut Job).len());
        let plain = best(|| fastmd::to_html(std::hint::black_box(src)).len());
        let none = best(|| to_html_with(std::hint::black_box(src), &opt, &mut Nothing).len());
        let quiet = best(|| to_html_with(std::hint::black_box(src), &opt, &mut Quiet).len());
        println!("{name:7} to_html {plain:8.1}   hooks: no points {none:8.1}  all points, no edits {quiet:8.1} ({:+.1}%)", (quiet / plain - 1.0) * 100.0);
        assert!(lazy_events(src, opt).contains("<h1 id=\"") || lazy_events(src, opt).contains("<h2 id=\""), "the job wrote no heading ids");
        println!("{name:7} pulldown {pd:8.1}   fastmd events {ev:8.1}   fastmd hooks {hk:8.1}   (events {:.2}x, hooks {:.2}x of pulldown)", pd / ev, pd / hk);
    }
}

struct Points(Wants);
impl Hooks for Points {
    fn wants(&self) -> Wants {
        self.0
    }
}

#[allow(dead_code)]
pub fn per_point() {
    let opt = Options::default();
    println!("--- cost of each hook point asked for, nothing changed (% over to_html)");
    let sets: [(&str, Wants); 7] = [
        ("heading", Wants::HEADING),
        ("link", Wants::LINK),
        ("image", Wants::IMAGE),
        ("table", Wants::TABLE),
        ("code", Wants::CODE),
        ("html", Wants::HTML),
        ("all", Wants::ALL),
    ];
    for (name, src) in [("posts", include_str!("../corpus/posts.md")), ("readme", include_str!("../corpus/readme.md")), ("spec", include_str!("../corpus/spec-0.31.2.txt"))] {
        let plain = best(|| fastmd::to_html(std::hint::black_box(src)).len());
        let mut row = format!("{name:7} to_html {plain:7.1} |");
        for (n, w) in sets {
            let t = best(|| to_html_with(std::hint::black_box(src), &opt, &mut Points(w)).len());
            row.push_str(&format!(" {n} {:+.1}%", (t / plain - 1.0) * 100.0));
        }
        println!("{row}");
    }
}

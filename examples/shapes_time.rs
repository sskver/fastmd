//! the same job three ways: plain html, hooks, and a rewrite over the event stream.
//! the job: give every heading an id made from its text, and prefix relative link destinations
//! with /blog

use fastmd::events::{push_html, Event, Parser, Tag, TagEnd};
use fastmd::hooks::{to_html_with, Hooks, HEADING, LINK};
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

fn strip_tags(html: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in html.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out
}

struct Job;
impl Hooks for Job {
    fn wants(&self) -> u8 {
        HEADING | LINK
    }
    fn heading_attrs(&mut self, _level: u8, inner: &str) -> Option<String> {
        Some(format!(" id=\"{}\"", slug(&strip_tags(inner))))
    }
    fn link_dest(&mut self, dest: &mut String) {
        if dest.starts_with('/') {
            dest.insert_str(0, "/blog");
        }
    }
}

struct Nothing;
impl Hooks for Nothing {
    fn wants(&self) -> u8 {
        0
    }
}

fn via_events(src: &str, opt: Options) -> String {
    let mut out: Vec<Event> = Vec::new();
    let mut it = Parser::new_ext(src, opt);
    while let Some(ev) = it.next() {
        match ev {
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
                out.push(Event::Html(format!("<h{level} id=\"{}\">", slug(&text)).into()));
                out.extend(inner);
                out.push(Event::Html(format!("</h{level}>\n").into()));
            }
            Event::Start(Tag::Link { kind, mut dest, title }) => {
                if dest.starts_with('/') {
                    dest = format!("/blog{dest}").into();
                }
                out.push(Event::Start(Tag::Link { kind, dest, title }));
            }
            e => out.push(e),
        }
    }
    let mut s = String::new();
    push_html(&mut s, out);
    s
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

fn main() {
    let opt = Options::default();
    for (name, src) in [("posts", include_str!("../corpus/posts.md")), ("readme", include_str!("../corpus/readme.md")), ("spec", include_str!("../corpus/spec-0.31.2.txt"))] {
        let by_hooks = to_html_with(src, &opt, &mut Job);
        let by_events = via_events(src, opt);
        // the heading hook writes no newline before the tag and the rewrite adds one, compare modulo that
        let norm = |s: &str| s.replace("\n\n", "\n");
        let same = norm(&by_hooks) == norm(&by_events);
        if !same {
            let (a, b) = (norm(&by_hooks), norm(&by_events));
            let at = a.bytes().zip(b.bytes()).position(|(x, y)| x != y).unwrap_or(0);
            eprintln!("{name}: differ at {at}\n hooks : {:?}\n events: {:?}", &a[at.saturating_sub(60)..(at + 60).min(a.len())], &b[at.saturating_sub(60)..(at + 60).min(b.len())]);
        }
        let plain = best(|| fastmd::to_html(std::hint::black_box(src)).len());
        let nothing = best(|| to_html_with(std::hint::black_box(src), &opt, &mut Nothing).len());
        let job = best(|| to_html_with(std::hint::black_box(src), &opt, &mut Job).len());
        let ev_plain = {
            best(|| {
                let mut s = String::new();
                push_html(&mut s, Parser::new(std::hint::black_box(src)));
                s.len()
            })
        };
        let ev_job = best(|| via_events(std::hint::black_box(src), opt).len());
        println!(
            "{name:7} to_html {plain:7.1}  hooks(none) {nothing:7.1}  hooks(job) {job:7.1}   events->html {ev_plain:7.1}  events(job) {ev_job:7.1}   same output: {same}"
        );
    }
}

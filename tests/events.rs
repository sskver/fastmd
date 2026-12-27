//! the event stream, written back as html, must be the html the converter writes

#![cfg(feature = "events")]

use fastmd::events::{push_html, Event, Parser, Tag};
use fastmd::{to_html_opt, Options};

fn via_events(src: &str, opt: Options) -> String {
    let mut out = String::new();
    push_html(&mut out, Parser::new_ext(src, opt));
    out
}

fn gfm_no_fn() -> Options {
    Options { tables: true, tasklists: true, ..Default::default() }
}

fn spec_inputs() -> Vec<String> {
    const FENCE: &str = "````````````````````````````````";
    let spec = std::fs::read_to_string("corpus/spec-0.31.2.txt").unwrap();
    let mut out = Vec::new();
    let mut lines = spec.lines();
    while let Some(line) = lines.next() {
        if !(line.starts_with(FENCE) && line[FENCE.len()..].trim_start().starts_with("example")) {
            continue;
        }
        let mut block = Vec::new();
        for l in lines.by_ref() {
            if l.starts_with(FENCE) {
                break;
            }
            block.push(l);
        }
        if let Some(dot) = block.iter().position(|l| *l == ".") {
            out.push(block[..dot].join("\n").replace('→', "\t") + "\n");
        }
    }
    out
}

fn report(what: &str, bad: &[(String, String, String)]) {
    for (src, want, got) in bad.iter().take(5) {
        eprintln!("--- {what}\ninput: {src:?}\nwant:  {want:?}\ngot:   {got:?}");
    }
    assert!(bad.is_empty(), "{what}: {} of the inputs differ", bad.len());
}

#[test]
fn spec_examples_match() {
    for opt in [Options::default(), gfm_no_fn()] {
        let mut bad = Vec::new();
        for src in spec_inputs() {
            let want = to_html_opt(&src, &opt);
            let got = via_events(&src, opt);
            if want != got {
                bad.push((src, want, got));
            }
        }
        report("spec", &bad);
    }
}

#[test]
fn corpora_match() {
    let mut files = vec!["corpus/readme.md".to_string(), "corpus/posts.md".to_string(), "corpus/spec-0.31.2.txt".to_string()];
    if let Ok(rd) = std::fs::read_dir("corpus/posts") {
        files.extend(rd.flatten().map(|e| e.path().to_string_lossy().into_owned()));
    }
    for f in files {
        let Ok(src) = std::fs::read_to_string(&f) else { continue };
        for opt in [Options::default(), gfm_no_fn()] {
            let want = to_html_opt(&src, &opt);
            let got = via_events(&src, opt);
            if want != got {
                let at = want.bytes().zip(got.bytes()).position(|(a, b)| a != b).unwrap_or(want.len().min(got.len()));
                let from = at.saturating_sub(80);
                panic!(
                    "{f}: first difference at byte {at}\nwant: {:?}\ngot:  {:?}",
                    &want[from..(at + 80).min(want.len())],
                    &got[from..(at + 80).min(got.len())]
                );
            }
        }
    }
}

#[test]
fn generated_documents_match() {
    const V: &[&str] = &[
        "", "", "a", "b c", "> ", "- ", "* ", "+ ", "1. ", "2) ", "  ", "    ", "\t", "```", "~~~", "``` js", "<div>", "</div>",
        "<!--", "-->", "---", "***", "===", "# ", "## h", "\\", "[a]: /u", "[a]", "[a](/u \"t\")", "![i](u)", "|", "a|b", "|a|b|",
        "---|---", ":-:|-", "- [ ] ", "- [x] ", "<http://x.y>", "<a@b.c>", "`c`", "*e*", "**s**", "~~d~~", "&amp;", "&copy;", "\u{e9}",
        "  \n", "x\\|y", "_u_", "<b>", "&#35;",
    ];
    let mut s: u64 = 0x2545_F491_4F6C_DD1D;
    let mut next = move || {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        s
    };
    let mut bad = Vec::new();
    for _ in 0..20000 {
        let mut doc = String::new();
        for _ in 0..(next() % 8 + 1) {
            for _ in 0..(next() % 4 + 1) {
                doc.push_str(V[(next() % V.len() as u64) as usize]);
            }
            doc.push('\n');
        }
        for opt in [Options::default(), gfm_no_fn()] {
            let want = to_html_opt(&doc, &opt);
            let got = via_events(&doc, opt);
            if want != got {
                bad.push((doc.clone(), want, got));
            }
        }
    }
    report("generated", &bad);
}

fn safe() -> Options {
    Options { safe: true, ..Default::default() }
}

fn safe_gfm() -> Options {
    Options { safe: true, tables: true, tasklists: true, ..Default::default() }
}

#[test]
fn safe_mode_spec_examples_match() {
    for opt in [safe(), safe_gfm()] {
        let mut bad = Vec::new();
        for src in spec_inputs() {
            let want = to_html_opt(&src, &opt);
            let got = via_events(&src, opt);
            if want != got {
                bad.push((src, want, got));
            }
        }
        report("safe spec", &bad);
    }
}

#[test]
fn safe_mode_hand_picked_cases_match() {
    let cases = [
        "<b>x</b> a <!-- c --> &lt;",
        "<div>\nx\n</div>\n\npara <i>t</i>",
        "- <b>x</b>\n\n> <div>\n> y\n> </div>",
        "para\n\n<script>\nalert(1)\n</script>\n\nafter\n",
        "[a](javascript:alert(1)) [b](JaVaScRiPt:x) [c](&#106;avascript:x) [d](vbscript:x) [e](file:///etc/passwd)\n",
        "[ok](https://x.org) [rel](/p) [mail](mailto:a@b.c) [d](data:text/html;base64,AAAA)\n",
        "[png](data:image/png;base64,AAAA) [svg](data:image/svg+xml;base64,AAAA) ![j](data:image/jpeg;base64,AAAA)\n",
        "![x](javascript:alert(1)) ![ok](/a.png \"t\")\n",
        "<javascript:alert(1)> <https://x.org> <a@b.c> <vbscript:y>\n",
        "![alt with <b>html</b> inside](/u) ![and <i>more</i>](javascript:x)\n",
        "[ref][r] and [r2] and [r3]\n\n[r]: javascript:x\n[r2]: /fine\n[r3]: data:text/html,hi\n",
        "[a <b>x</b> b](/u) and *<i>em</i>* and `<code>` and <br/> end\n",
        "www.example.com and http://a.b/c and me@example.com\n",
    ];
    let mut bad = Vec::new();
    for src in cases {
        for opt in [safe(), safe_gfm()] {
            let want = to_html_opt(src, &opt);
            let got = via_events(src, opt);
            if want != got {
                bad.push((src.to_string(), want, got));
            }
        }
    }
    report("safe hand-picked", &bad);
}

/// a consumer that writes its own html from the events must not get raw html or a dangerous url either
#[test]
fn safe_mode_stream_carries_no_raw_html_or_dangerous_destination() {
    let src = "<b>x</b> [a](javascript:alert(1)) ![i](vbscript:y) <javascript:z>\n\n<div>\nq\n</div>\n";
    for ev in Parser::new_ext(src, safe()) {
        match ev {
            Event::Html(s) | Event::InlineHtml(s) => {
                assert!(s.contains("raw HTML omitted"), "raw html in the safe stream: {s:?}");
            }
            Event::Start(Tag::Link { dest, .. }) | Event::Start(Tag::Image { dest, .. }) => {
                assert_eq!(&*dest, "", "dangerous destination kept: {dest:?}");
            }
            _ => {}
        }
    }
    // and it is unchanged when safe mode is off: the raw html and the url arrive as written
    let plain: Vec<_> = Parser::new_ext(src, Options::default()).collect();
    assert!(plain.iter().any(|e| matches!(e, Event::InlineHtml(s) if &**s == "<b>")));
    assert!(plain.iter().any(|e| matches!(e, Event::Start(Tag::Link { dest, .. }) if dest.starts_with("javascript:"))));
}

#[test]
fn deep_nesting_needs_no_stack() {
    let n = 100_000;
    for src in ["![".repeat(n) + "a" + &"](u)".repeat(n), "[![".repeat(n) + "a" + &"](i)](u)".repeat(n)] {
        std::thread::Builder::new()
            .stack_size(128 << 10)
            .spawn(move || {
                let (mut depth, mut deepest) = (0i64, 0);
                for e in fastmd::events::Parser::new(&src) {
                    match e {
                        fastmd::events::Event::Start(_) => depth += 1,
                        fastmd::events::Event::End(_) => depth -= 1,
                        _ => {}
                    }
                    deepest = deepest.max(depth);
                }
                assert_eq!(depth, 0);
                assert!(deepest > 1);
                let mut out = String::new();
                fastmd::events::push_html(&mut out, fastmd::events::Parser::new(&src));
                assert_eq!(out, fastmd::to_html(&src));
            })
            .unwrap()
            .join()
            .unwrap();
    }
}

#[test]
fn footnote_references_are_events() {
    let o = Options { footnotes: true, ..Default::default() };
    let src = "x [^A] [^b] y\n\n[^a]: note";
    let refs: Vec<String> = Parser::new_ext(src, o)
        .filter_map(|e| match e {
            Event::FootnoteReference(l) => Some(l.to_string()),
            _ => None,
        })
        .collect();
    assert_eq!(refs, ["A"]);
    // without a section to point at, the reference stays readable
    assert!(via_events(src, o).starts_with("<p>x [^A] [^b] y</p>"));
}

#[test]
fn references_expand_as_far_as_in_html() {
    let src = format!("{}\r\n[r]: /{}\r\n\r\n{}", "k\r\n\r\n".repeat(50_000), "x".repeat(1000), "[r]\r\n\r\n".repeat(300));
    assert!(via_events(&src, Options::default()) == fastmd::to_html(&src));
    let o = Options { front_matter: true, ..Default::default() };
    let src = format!("\u{feff}---\n{}---\n\n[r]: /{}\n\n{}", "a: 1\n".repeat(50_000), "x".repeat(1000), "[r]\n\n".repeat(300));
    assert!(via_events(&src, o) == to_html_opt(&src, &o));
}

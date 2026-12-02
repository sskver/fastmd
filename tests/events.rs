//! the event stream, written back as html, must be the html the converter writes

#![cfg(feature = "events")]

use fastmd::events::{push_html, Parser};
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

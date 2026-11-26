//! Runs the ~700 examples embedded in the CommonMark spec file against
//! fastmd. The spec txt IS the test suite: each `` example `` fence holds
//! markdown, a `.` separator line, and the expected html.

use std::fs;

struct Case {
    num: usize,
    section: String,
    markdown: String,
    expected: String,
}

fn parse_cases(spec: &str) -> Vec<Case> {
    const FENCE: &str = "````````````````````````````````"; // 32 backticks
    let mut cases = Vec::new();
    let mut section = String::new();
    let mut lines = spec.lines().peekable();
    let mut num = 0;

    while let Some(line) = lines.next() {
        if line.starts_with("# ") || line.starts_with("## ") {
            section = line.trim_start_matches('#').trim().to_string();
            continue;
        }
        if !(line.starts_with(FENCE) && line[FENCE.len()..].trim_start().starts_with("example")) {
            continue;
        }
        // skip examples flagged "skip"
        if line[FENCE.len()..].split_whitespace().any(|a| a == "skip") {
            continue;
        }
        let mut block = Vec::new();
        let mut closed = false;
        while let Some(l) = lines.next() {
            if l.starts_with(FENCE) {
                closed = true;
                break;
            }
            block.push(l);
        }
        if !closed {
            continue;
        }
        num += 1;
        // split on the lone "." separator
        match block.iter().position(|l| *l == ".") {
            Some(dot) => {
                // the spec txt renders tabs as "→"; the official harness
                // converts them back to real tabs
                let markdown = block[..dot].join("\n").replace('→', "\t") + "\n";
                let expected = block[dot + 1..].join("\n").replace('→', "\t") + "\n";
                cases.push(Case { num, section: section.clone(), markdown, expected });
            }
            None => eprintln!("case {num}: no '.' separator, skipped"),
        }
    }
    cases
}

fn norm(s: &str) -> String {
    // the official harness compares exact strings; keep that, but allow a
    // missing single trailing newline at the very end of the document
    let t = s.trim_end_matches('\n');
    format!("{}\n", t)
}

#[test]
fn spec_conformance() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/corpus/spec-0.31.2.txt");
    let spec = fs::read_to_string(path).expect("missing corpus/spec-0.31.2.txt");
    let cases = parse_cases(&spec);
    assert!(cases.len() > 650, "only parsed {} cases - parser bug?", cases.len());

    let mut failures: Vec<(&Case, String)> = Vec::new();
    for c in &cases {
        let got = fastmd::to_html(&c.markdown);
        if norm(&got) != norm(&c.expected) {
            failures.push((c, got));
        }
    }

    let verbose = std::env::var("SPEC_VERBOSE").is_ok();
    let show = if verbose { failures.len() } else { 15 };
    for (c, got) in failures.iter().take(show) {
        eprintln!(
            "\n=== case {} [{}] ===\n--- md ---\n{}--- want ---\n{}--- got  ---\n{}",
            c.num, c.section, c.markdown, c.expected, got
        );
    }
    eprintln!(
        "\nspec: {}/{} passed ({:.1}%), {} failures",
        cases.len() - failures.len(),
        cases.len(),
        100.0 * (cases.len() - failures.len()) as f64 / cases.len() as f64,
        failures.len()
    );
    assert!(failures.is_empty(), "{} spec examples failing", failures.len());
}

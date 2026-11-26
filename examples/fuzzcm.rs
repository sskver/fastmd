//! differential fuzz against the reference binary: generates documents with
//! the same modes as `fuzzout` and compares our output with
//! `cmark --unsafe`'s, one subprocess per document.
//!
//! `cargo run --release --example fuzzcm -- <cmark-path> <seed> <mode> <count>`
//! prints the first few disagreements on stdout and a summary line at the end.
use std::io::Write;
use std::process::{Command, Stdio};

#[path = "fuzzgen/mod.rs"]
mod fuzzgen;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let cmark = match a.first() {
        Some(p) => p.clone(),
        None => {
            eprintln!("usage: fuzzcm <cmark-path> [seed] [mode] [count]");
            std::process::exit(2);
        }
    };
    let seed: u64 = a.get(1).and_then(|s| s.parse().ok()).unwrap_or(1);
    let mode: usize = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(0);
    let count: usize = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(4000);
    let mut st = seed.wrapping_mul(0x9E3779B97F4A7C15) | 1;
    let mut next = move |n: usize| {
        st = st
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((st >> 33) as usize) % n
    };
    // --tsv prints `input \t ours \t cmark` per document instead of only the
    // disagreements, so two builds' runs can be joined on the cmark column and
    // counted as fixed / broken / unchanged against the reference
    let tsv = a.iter().any(|s| s == "--tsv");
    let out = std::io::stdout();
    let mut w = out.lock();
    let mut agree = 0usize;
    let mut shown = 0usize;
    for k in 0..count {
        let s = fuzzgen::gen(mode, &mut next);
        let ours = fastmd::to_html(&s);
        let mut child = Command::new(&cmark)
            .args(["--unsafe"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn cmark");
        // a write error here is cmark having already exited; the output read
        // below is then whatever it managed to print, which the comparison
        // treats as a disagreement
        let _ = child.stdin.take().unwrap().write_all(s.as_bytes());
        let got = child.wait_with_output().expect("wait cmark");
        let theirs = String::from_utf8_lossy(&got.stdout).to_string();
        // cmark ends its output with a newline; to_html does not always
        let norm = |t: &str| t.trim_end_matches('\n').to_string();
        if tsv {
            let esc = |t: &str| t.replace('\n', "\\n").replace('\t', "\\t");
            writeln!(w, "{}\t{}\t{}", esc(&s), esc(&norm(&ours)), esc(&norm(&theirs))).unwrap();
            if norm(&ours) == norm(&theirs) {
                agree += 1;
            }
            continue;
        }
        if norm(&ours) == norm(&theirs) {
            agree += 1;
        } else if shown < 12 {
            shown += 1;
            writeln!(
                w,
                "--- #{k} seed {seed} mode {mode}\nin:  {:?}\nfm:  {:?}\ncm:  {:?}",
                s,
                ours,
                theirs
            )
            .unwrap();
        }
    }
    if !tsv {
        writeln!(
            w,
            "seed {seed} mode {mode}: {agree}/{count} agree ({:.2}%)",
            100.0 * agree as f64 / count as f64
        )
        .unwrap();
    } else {
        eprintln!("seed {seed} mode {mode}: {agree}/{count} agree ({:.2}%)",
            100.0 * agree as f64 / count as f64);
    }
}

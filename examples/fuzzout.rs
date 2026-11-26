//! prints one converted document per line for a deterministic generator, so
//! two builds can be diffed against each other (and the same inputs fed to
//! cmark with `fuzzcm`).
//! `cargo run --release --example fuzzout <seed> <mode> <count>`
use std::io::Write;

#[path = "fuzzgen/mod.rs"]
mod fuzzgen;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let seed: u64 = args.first().and_then(|s| s.parse().ok()).unwrap_or(1);
    let mode: usize = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    let count: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(4000);
    let mut st = seed.wrapping_mul(0x9E3779B97F4A7C15) | 1;
    let mut next = move |n: usize| {
        st = st
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((st >> 33) as usize) % n
    };
    let stdout = std::io::stdout();
    let mut w = stdout.lock();
    for _ in 0..count {
        let s = fuzzgen::gen(mode, &mut next);
        let out = fastmd::to_html(&s);
        // one line per document: newlines and tabs inside are escaped so the
        // line structure stays parseable by the diff driver
        let _ = writeln!(
            w,
            "{}\t{}",
            s.replace('\n', "\\n").replace('\t', "\\t"),
            out.replace('\n', "\\n").replace('\t', "\\t")
        );
    }
}

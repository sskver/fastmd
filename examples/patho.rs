//! times the reviewer's pathological inputs (REVIEW.md finding 4) for
//! fastmd, with pulldown-cmark as the control, and measures how each
//! shape scales when its parameter doubles. run in release mode:
//! `cargo run --release --example patho`.
//!
//! the scaling table is the honest version of the `shapes_scale_linearly`
//! test: every size is generated from the shape's own generator (never
//! `small.repeat(2)`, which doubles the *text* of a nested shape and not
//! its depth), each timing is the best of several runs (interference only
//! adds time), and the inputs are big enough that the smaller one costs
//! milliseconds rather than timer noise.

use std::time::{Duration, Instant};

/// shortest of `reps` timings of `f`
fn best(reps: usize, f: impl Fn()) -> Duration {
    let mut tmin = Duration::MAX;
    for _ in 0..reps {
        let t0 = Instant::now();
        f();
        tmin = tmin.min(t0.elapsed());
    }
    tmin
}

fn convert(s: &str) -> String {
    let out = fastmd::to_html(s);
    std::hint::black_box(&out);
    out
}

fn time(label: &str, s: &str, reps: usize) {
    let fast = best(reps, || {
        convert(s);
    });
    let pull = best(reps, || {
        let opts = pulldown_cmark::Options::empty();
        let it = pulldown_cmark::Parser::new_ext(s, opts);
        let mut out = String::new();
        pulldown_cmark::html::push_html(&mut out, it);
        std::hint::black_box(&out);
    });
    println!(
        "{label:24} {:>10} {:>12} {:>8}",
        format!("{:.1}ms", fast.as_secs_f64() * 1e3),
        format!("{:.1}ms", pull.as_secs_f64() * 1e3),
        format!("{:.1}x", fast.as_secs_f64() / pull.as_secs_f64()),
    );
}

/// time the shape at n and at 2n and report the growth factor: about 2
/// for a linear shape, 4 for a quadratic one, 8 for a cubic one
fn scale(label: &str, gen: impl Fn(usize) -> String, n: usize, reps: usize) {
    let (a, b) = (gen(n), gen(n * 2));
    let ta = best(reps, || {
        convert(&a);
    });
    let tb = best(reps, || {
        convert(&b);
    });
    println!(
        "{label:24} {:>7} {:>10} {:>10} {:>8}",
        format!("{}KB", b.len() / 1024),
        format!("{:.1}ms", ta.as_secs_f64() * 1e3),
        format!("{:.1}ms", tb.as_secs_f64() * 1e3),
        format!("{:.2}x", tb.as_secs_f64() / ta.as_secs_f64().max(1e-6)),
    );
}

fn main() {
    println!(
        "\n== fastmd vs pulldown-cmark ==\n{:24} {:>10} {:>12} {:>8}",
        "input", "fastmd", "pulldown", "ratio"
    );
    let cases: Vec<(&str, String, usize)> = vec![
        ("\"- \"*4000+a", "- ".repeat(4000) + "a", 3),
        ("\"*a* \"*50000", "*a* ".repeat(50000), 1),
        ("\"*a\"*50000", "*a".repeat(50000), 1),
        ("[ + ][[*50000", "[".to_string() + &"][[".repeat(50000), 1),
        ("\"[](\"*50000", "[](".repeat(50000), 1),
        ("\"<http://\"*50000", "<http://".repeat(50000), 1),
        ("nested list 800", format!("{}a", "- ".repeat(800)), 3),
        ("\"*\"*20000+a+\"*\"*20000", "*".repeat(20000) + "a" + &"*".repeat(20000), 1),
        ("badge flood n=8000", "*[_a".repeat(8000) + &"_](u)*".repeat(8000), 1),
        ("comment flood 350KB", "a <!-- ".repeat(50000), 1),
        ("pi flood 200KB", "a <?".repeat(50000), 1),
        ("cdata flood", "a <![CDATA[".repeat(12500), 1),
        ("decl flood", "a <!X ".repeat(50000), 1),
        ("escaped backtick 160KB", ")\\````".repeat(26664), 1),
        // the two round-4 shapes: emphasis runs broken by an escape, and
        // `<` openers with their `>` far behind
        ("***\\ flood 160KB", "***\\".repeat(40000), 1),
        ("***]*** flood 280KB", "***]***".repeat(40000), 1),
        ("autolink cand 280KB", "__<?".repeat(40000) + "a" + &"]]>".repeat(40000), 1),
        ("**/backtick n=20001", "**".repeat(20001) + "a" + &"`**".repeat(20001), 1),
        ("indented list 800", (0..800).map(|i| " ".repeat(2 * i) + "- a\n").collect(), 3),
        ("marker list 800x800", format!("{}a", "  - ".repeat(800)).repeat(800), 1),
        ("quote-list 10k", "> - ".repeat(10000) + "a", 1),
        (
            // the R3-2 shape: the definition scan must run once for the
            // document, not once per level of nesting
            "deep list + fwd ref",
            {
                let mut s = String::new();
                for i in 0..800 {
                    s.push_str(&" ".repeat(2 * i));
                    s.push_str("- a [y]\n");
                }
                s + "\n[y]: /u\n"
            },
            3,
        ),
    ];
    for (label, s, reps) in cases {
        if reps == 0 {
            continue;
        }
        time(label, &s, reps);
    }

    if std::env::args().any(|a| a == "--table") {
        return; // the historical columns only need the first table
    }
    println!(
        "\n== scaling n -> 2n (best of 3) ==\n{:24} {:>7} {:>10} {:>10} {:>8}",
        "shape", "2n size", "t(n)", "t(2n)", "growth"
    );
    // the same n the shapes_scale_linearly test uses, so the table below
    // is what that guard actually sees
    scale("comment flood", |n| "a <!-- ".repeat(n), 20000, 3);
    scale("pi flood", |n| "a <?".repeat(n), 25000, 3);
    scale("cdata flood", |n| "a <![CDATA[".repeat(n), 12500, 3);
    scale("declaration flood", |n| "a <!X ".repeat(n), 25000, 3);
    scale("emphasis pairs", |n| "*a* ".repeat(n), 25000, 3);
    scale("emphasis openers", |n| "*a".repeat(n), 25000, 3);
    scale("empty link flood", |n| "[](".repeat(n), 25000, 3);
    scale("autolink flood", |n| "<http://".repeat(n), 25000, 3);
    scale("bracket flood", |n| "[".to_string() + &"][[".repeat(n), 12500, 3);
    scale("escaped-star emph", |n| "***\\".repeat(n), 20000, 3);
    scale("star-bracket emph", |n| "***]***".repeat(n), 10000, 3);
    scale("autolink candidates", |n| "__<?".repeat(n) + "a" + &"]]>".repeat(n), 20000, 3);
    scale("list chain", |n| "- ".repeat(n) + "a", 2000, 3);
    scale("quote chain", |n| "> ".repeat(n) + "a", 4000, 3);
    scale("quote-list chain", |n| "> - ".repeat(n) + "a", 2500, 3);
    scale("ordered chain", |n| "1. ".repeat(n), 2000, 3);
    scale("badge flood", |n| "*[_a".repeat(n) + &"_](u)*".repeat(n), 1000, 3);
    scale("escaped backtick", |n| ")\\````".repeat(n), 3000, 3);
    scale("**/backtick odd", |n| {
        let n = n | 1;
        "**".repeat(n) + "a" + &"`**".repeat(n)
    }, 2500, 3);
    scale("**/backtick odd (big)", |n| {
        let n = n | 1;
        "**".repeat(n) + "a" + &"`**".repeat(n)
    }, 10000, 3);
    scale("indented list depth", |n| (0..n).map(|i| " ".repeat(2 * i) + "- a\n").collect(), 200, 3);
    scale("marker list width", |n| format!("{}a", "  - ".repeat(n)).repeat(n), 200, 3);
    // the three quadratic shapes round 4's sweep turned up, unfixed
    scale("def-line bracket flood", |n| "  [x]: /u\n[".repeat(n), 4000, 3);
    scale("image tail flood", |n| {
        "![ \n".repeat(n) + "a" + &"](u)".repeat(n)
    }, 4000, 3);
    scale("cdata tail flood", |n| "](u)<?<![CDATA[".repeat(n), 4000, 3);
}

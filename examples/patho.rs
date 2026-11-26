//! times the reviewer's pathological inputs (REVIEW.md finding 4) for
//! fastmd, with pulldown-cmark as the control. run in release mode.

use std::time::Instant;

fn time(label: &str, s: &str, reps: usize) {
    let t0 = Instant::now();
    for _ in 0..reps {
        let out = fastmd::to_html(s);
        std::hint::black_box(&out);
    }
    let fast = t0.elapsed() / reps as u32;
    let t0 = Instant::now();
    for _ in 0..reps {
        let opts = pulldown_cmark::Options::empty();
        let it = pulldown_cmark::Parser::new_ext(s, opts);
        let mut out = String::new();
        pulldown_cmark::html::push_html(&mut out, it);
        std::hint::black_box(&out);
    }
    let pull = t0.elapsed() / reps as u32;
    println!(
        "{label:24} {:>10} {:>12} {:>8}",
        format!("{:.1}ms", fast.as_secs_f64() * 1e3),
        format!("{:.1}ms", pull.as_secs_f64() * 1e3),
        format!("{:.1}x", fast.as_secs_f64() / pull.as_secs_f64()),
    );
}

fn main() {
    println!("{:24} {:>10} {:>12} {:>8}", "input", "fastmd", "pulldown", "ratio");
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
        ("indented list 800", (0..800).map(|i| " ".repeat(2 * i) + "- a\n").collect(), 3),
        ("marker list 800x800", format!("{}a", "  - ".repeat(800)).repeat(800), 1),
        ("quote-list 10k", "> - ".repeat(10000) + "a", 1),
    ];
    for (label, s, reps) in cases {
        if reps == 0 {
            continue;
        }
        time(label, &s, reps);
    }
}

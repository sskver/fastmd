//! the event stream against pulldown-cmark's, and against the plain html path

use criterion::{black_box, criterion_group, criterion_main, Criterion};

fn bench(c: &mut Criterion) {
    let corpora = [
        ("spec", include_str!("../corpus/spec-0.31.2.txt")),
        ("readme", include_str!("../corpus/readme.md")),
        ("posts", include_str!("../corpus/posts.md")),
    ];
    for (name, src) in corpora {
        let mut g = c.benchmark_group(format!("events/{name}"));
        g.bench_function("fastmd html", |b| b.iter(|| fastmd::to_html(black_box(src))));
        g.bench_function("fastmd events (count)", |b| {
            b.iter(|| fastmd::events::Parser::new(black_box(src)).count())
        });
        g.bench_function("fastmd events (html)", |b| {
            b.iter(|| {
                let mut out = String::with_capacity(src.len() * 3 / 2);
                fastmd::events::push_html(&mut out, fastmd::events::Parser::new(black_box(src)));
                out
            })
        });
        g.bench_function("pulldown events (count)", |b| {
            b.iter(|| pulldown_cmark::Parser::new(black_box(src)).count())
        });
        g.bench_function("pulldown events (html)", |b| {
            b.iter(|| {
                let mut out = String::with_capacity(src.len() * 3 / 2);
                pulldown_cmark::html::push_html(&mut out, pulldown_cmark::Parser::new(black_box(src)));
                out
            })
        });
        g.finish();
    }
}

criterion_group!(benches, bench);
criterion_main!(benches);

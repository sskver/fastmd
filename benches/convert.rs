use criterion::{criterion_group, criterion_main, Criterion};
use pulldown_cmark::{html, Parser};

fn bench(c: &mut Criterion) {
    let spec = include_str!("../corpus/spec-0.31.2.txt");
    let readme = include_str!("../corpus/readme.md");
    let posts = include_str!("../corpus/posts.md");

    c.bench_function("fastmd/spec", |b| b.iter(|| fastmd::to_html(criterion::black_box(spec))));
    c.bench_function("pulldown-cmark/spec", |b| {
        b.iter(|| {
            let mut out = String::new();
            html::push_html(&mut out, Parser::new(criterion::black_box(spec)));
            out
        })
    });
    c.bench_function("fastmd/readme", |b| b.iter(|| fastmd::to_html(criterion::black_box(readme))));
    c.bench_function("pulldown-cmark/readme", |b| {
        b.iter(|| {
            let mut out = String::new();
            html::push_html(&mut out, Parser::new(criterion::black_box(readme)));
            out
        })
    });
    c.bench_function("fastmd/posts", |b| b.iter(|| fastmd::to_html(criterion::black_box(posts))));
    c.bench_function("pulldown-cmark/posts", |b| {
        b.iter(|| {
            let mut out = String::new();
            html::push_html(&mut out, Parser::new(criterion::black_box(posts)));
            out
        })
    });

    // the slowest repeated pattern a search over random ones found for fastmd: each `[a](` looks like
    // an inline link, and its destination is read until the paren limit says it is none
    let nasty = r"(\](u)\](u)\](u)[a]".repeat(3048);
    c.bench_function("fastmd/nasty", |b| b.iter(|| fastmd::to_html(criterion::black_box(&nasty))));
    c.bench_function("pulldown-cmark/nasty", |b| {
        b.iter(|| {
            let mut out = String::new();
            html::push_html(&mut out, Parser::new(criterion::black_box(&nasty)));
            out
        })
    });

    let al = fastmd::Options { autolinks: true, ..Default::default() };
    for (name, src) in [("spec", spec), ("readme", readme), ("posts", posts)] {
        c.bench_function(&format!("fastmd-autolinks/{name}"), |b| b.iter(|| fastmd::to_html_opt(criterion::black_box(src), &al)));
    }
}

criterion_group!(benches, bench);
criterion_main!(benches);

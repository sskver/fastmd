use pulldown_cmark::{html, Options, Parser};
use std::time::Instant;

fn main() {
    let spec = include_str!("../corpus/spec-0.31.2.txt");
    let posts = include_str!("../corpus/posts.md");
    let readme = include_str!("../corpus/readme.md");
    let mut fa: Vec<f64> = Vec::new();
    let mut pu: Vec<f64> = Vec::new();
    let mut fp: Vec<f64> = Vec::new();
    let mut pp: Vec<f64> = Vec::new();
    let mut fr: Vec<f64> = Vec::new();
    let mut pr: Vec<f64> = Vec::new();
    for _ in 0..300 {
        let t = Instant::now();
        let o = fastmd::to_html(spec);
        fa.push(t.elapsed().as_secs_f64() * 1e6);
        let t = Instant::now();
        let mut s = String::new();
        html::push_html(&mut s, Parser::new(spec));
        pu.push(t.elapsed().as_secs_f64() * 1e6);
        std::hint::black_box((&o, &s));

        let t = Instant::now();
        let o = fastmd::to_html(posts);
        fp.push(t.elapsed().as_secs_f64() * 1e6);
        let t = Instant::now();
        let mut s = String::new();
        html::push_html(&mut s, Parser::new(posts));
        pp.push(t.elapsed().as_secs_f64() * 1e6);
        std::hint::black_box((&o, &s));

        let t = Instant::now();
        let o = fastmd::to_html(readme);
        fr.push(t.elapsed().as_secs_f64() * 1e6);
        let t = Instant::now();
        let mut s = String::new();
        html::push_html(&mut s, Parser::new(readme));
        pr.push(t.elapsed().as_secs_f64() * 1e6);
        std::hint::black_box((&o, &s));
    }
    let med = |v: &mut Vec<f64>| {
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        v[v.len() / 2]
    };
    println!(
        "spec:   fastmd {:.0}us  pulldown {:.0}us  ratio {:.3}",
        med(&mut fa), med(&mut pu), med(&mut fa) / med(&mut pu)
    );
    println!(
        "posts:  fastmd {:.1}us  pulldown {:.1}us  ratio {:.3}",
        med(&mut fp), med(&mut pp), med(&mut fp) / med(&mut pp)
    );
    println!(
        "readme: fastmd {:.2}us  pulldown {:.2}us  ratio {:.3}",
        med(&mut fr), med(&mut pr), med(&mut fr) / med(&mut pr)
    );
}

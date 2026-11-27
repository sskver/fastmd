//! real-world differential test: our output must match pulldown-cmark on
//! the skver.space blog posts. pulldown runs with Options::all() minus
//! smart punctuation and YAML metadata - that is MORE than plain
//! CommonMark (tables, footnotes, heading attributes and other GFM-style
//! extensions stay on), which makes it a harder target, not an easier
//! one. pulldown does not escape `"` in text where cmark and the spec do,
//! so normalize that difference away; everything else must be
//! byte-identical.

use pulldown_cmark::{html, Options, Parser};

fn norm(s: &str) -> String {
    s.replace("&quot;", "\"")
        .lines()
        .map(|l| l.trim_end())
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_string()
}

#[test]
fn posts_match_pulldown() {
    let mut pdl_opts = Options::all();
    pdl_opts.remove(Options::ENABLE_SMART_PUNCTUATION);
    pdl_opts.remove(Options::ENABLE_YAML_STYLE_METADATA_BLOCKS);
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/corpus/posts");
    let mut checked = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "md") {
            continue;
        }
        let src = std::fs::read_to_string(&path).unwrap();
        let ours = norm(&fastmd::to_html(&src));
        let mut theirs = String::new();
        html::push_html(&mut theirs, Parser::new_ext(&src, pdl_opts));
        let theirs = norm(&theirs);
        assert_eq!(ours, theirs, "mismatch on {}", path.display());
        checked += 1;
    }
    assert!(checked >= 8, "expected posts in corpus, got {checked}");
}

#[test]
fn front_matter_is_stripped() {
    let src = "---\ntitle: hi\ntags: [a]\n---\n\n# Body\n";
    let out = fastmd::to_html_opt(src, &fastmd::Options { front_matter: true, ..Default::default() });
    assert_eq!(out, "<h1>Body</h1>\n");
    // without the option it is plain CommonMark: hr + paragraph + hr
    let out = fastmd::to_html(src);
    assert!(out.starts_with("<hr />"), "{out}");
    // unterminated front matter is not front matter
    let src2 = "---\nno close\n";
    let out = fastmd::to_html_opt(src2, &fastmd::Options { front_matter: true, ..Default::default() });
    assert!(out.starts_with("<hr />"), "{out}");
}

//! the hooks: a hook that changes nothing is the plain converter, and each edit changes only its
//! own spot

#![cfg(feature = "hooks")]

use fastmd::hooks::{to_html_with, Heading, Hooks, Image, Link, Wants, Wrap};
use fastmd::{to_html_opt, Options};

/// asks for every point (the default) and changes nothing
struct Quiet;
impl Hooks for Quiet {}

/// asks for every point, reads everything a hook can read, and changes nothing
struct Nosy;
impl Hooks for Nosy {
    fn heading(&mut self, h: &mut Heading<'_>) {
        let _ = (h.level(), h.html().len(), h.text().len());
    }
    fn link(&mut self, l: &mut Link<'_>) {
        let _ = (l.dest().len(), l.title().map(str::len), l.text().len(), l.is_autolink());
    }
    fn image(&mut self, i: &mut Image<'_>) {
        let _ = (i.src().len(), i.alt().len(), i.title().map(str::len));
    }
}

struct Nothing;
impl Hooks for Nothing {
    fn wants(&self) -> Wants {
        Wants::NONE
    }
}

fn all_options() -> Vec<Options> {
    vec![
        Options::default(),
        Options { tables: true, tasklists: true, ..Default::default() },
        Options { tables: true, tasklists: true, footnotes: true, autolinks: true, single_tilde: true, ..Default::default() },
        Options { safe: true, ..Default::default() },
    ]
}

fn corpora() -> Vec<String> {
    ["corpus/readme.md", "corpus/posts.md", "corpus/spec-0.31.2.txt"].iter().map(|f| std::fs::read_to_string(f).unwrap()).collect()
}

#[test]
fn hooks_that_change_nothing_reproduce_the_default() {
    for opt in all_options() {
        for src in corpora() {
            let want = to_html_opt(&src, &opt);
            assert_eq!(to_html_with(&src, &opt, &mut Nothing), want, "no points wanted");
            assert_eq!(to_html_with(&src, &opt, &mut Quiet), want, "every point, no edits");
            assert_eq!(to_html_with(&src, &opt, &mut Nosy), want, "every point, everything read");
        }
    }
}

#[test]
fn generated_documents_match_with_nosy_hooks() {
    const V: &[&str] = &[
        "", "", "a", "b c", "> ", "- ", "* ", "1. ", "  ", "    ", "\t", "```", "<div>", "---", "# ", "## h", "===", "\\", "[a]: /u", "[a]", "[a](/u \"t\")", "![i](u)",
        "![a [b](c) d](e)", "|", "a|b", "|a|b|", "---|---", "- [ ] ", "<http://x.y>", "<a@b.c>", "www.x.com", "`c`", "*e*", "**s**", "~~d~~", "&amp;", "&copy;",
        "\u{e9}", "[^1]", "[^1]: n", "x[^1]", "_u_", "<b>", "&#35;", "  \n", "# [l](/p)", "# a [^1]",
    ];
    let mut s: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next = move || {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        s
    };
    for _ in 0..15000 {
        let mut doc = String::new();
        for _ in 0..(next() % 8 + 1) {
            for _ in 0..(next() % 4 + 1) {
                doc.push_str(V[(next() % V.len() as u64) as usize]);
            }
            doc.push('\n');
        }
        for opt in all_options() {
            let want = to_html_opt(&doc, &opt);
            let got = to_html_with(&doc, &opt, &mut Nosy);
            assert_eq!(got, want, "input {doc:?}");
        }
    }
}

// ----------------------------------------------------------------------
// the jobs the api is for
// ----------------------------------------------------------------------

fn slug(text: &str) -> String {
    let mut s = String::new();
    for c in text.chars() {
        if c.is_alphanumeric() {
            s.extend(c.to_lowercase());
        } else if !s.ends_with('-') {
            s.push('-');
        }
    }
    s.trim_matches('-').to_string()
}

/// heading ids, anchors and a table of contents
#[derive(Default)]
struct Toc {
    entries: Vec<(u8, String, String)>,
}
impl Hooks for Toc {
    fn wants(&self) -> Wants {
        Wants::HEADING
    }
    fn heading(&mut self, h: &mut Heading<'_>) {
        let id = slug(h.text());
        self.entries.push((h.level(), id.clone(), h.text().to_string()));
        h.set_id(id.clone());
        h.after(format!(" <a class=\"anchor\" href=\"#{id}\">#</a>"));
    }
}

#[test]
fn heading_ids_anchors_and_a_toc() {
    let mut toc = Toc::default();
    let html = to_html_with("# Hello *big* &amp; \"quoted\" world\n\n## Second\n", &Options::default(), &mut toc);
    assert_eq!(
        html,
        "<h1 id=\"hello-big-quoted-world\">Hello <em>big</em> &amp; &quot;quoted&quot; world <a class=\"anchor\" href=\"#hello-big-quoted-world\">#</a></h1>\n\
         <h2 id=\"second\">Second <a class=\"anchor\" href=\"#second\">#</a></h2>\n"
    );
    assert_eq!(toc.entries[0], (1, "hello-big-quoted-world".to_string(), "Hello big & \"quoted\" world".to_string()));
    assert_eq!(toc.entries.len(), 2);
}

#[test]
fn heading_text_does_not_disturb_footnote_numbering() {
    let md = "# title[^a]\n\ntext[^b] and[^a]\n\n[^a]: first\n[^b]: second\n";
    let opt = Options { footnotes: true, ..Default::default() };
    assert_eq!(to_html_with(md, &opt, &mut Nosy), to_html_opt(md, &opt));
}

struct Links;
impl Hooks for Links {
    fn wants(&self) -> Wants {
        Wants::LINK
    }
    fn link(&mut self, l: &mut Link<'_>) {
        let dest = l.dest().to_string();
        if dest.starts_with("http") {
            l.attr("rel", "noopener");
            l.attr("target", "_blank");
        } else if dest.starts_with('/') {
            l.set_dest(format!("/blog{dest}"));
        }
        if l.is_autolink() {
            l.attr("data-auto", "1");
        }
    }
}

#[test]
fn external_links_get_attributes_and_relative_ones_a_prefix() {
    let md = "[ext](https://x.org/a?b=1&amp;c=2 \"t\") [rel](/p) [loc](q) <https://y.org> https://z.org\n";
    let opt = Options { autolinks: true, ..Default::default() };
    assert_eq!(
        to_html_with(md, &opt, &mut Links),
        "<p><a href=\"https://x.org/a?b=1&amp;c=2\" title=\"t\" rel=\"noopener\" target=\"_blank\">ext</a> \
         <a href=\"/blog/p\">rel</a> <a href=\"q\">loc</a> \
         <a href=\"https://y.org\" rel=\"noopener\" target=\"_blank\" data-auto=\"1\">https://y.org</a> \
         <a href=\"https://z.org\" rel=\"noopener\" target=\"_blank\" data-auto=\"1\">https://z.org</a></p>\n"
    );
}

struct Images;
impl Hooks for Images {
    fn wants(&self) -> Wants {
        Wants::IMAGE
    }
    fn image(&mut self, i: &mut Image<'_>) {
        i.attr("loading", "lazy");
        if let Some(t) = i.title().map(str::to_string) {
            i.wrap("<figure>", format!("<figcaption>{t}</figcaption></figure>"));
            i.remove_title();
        }
    }
}

#[test]
fn images_get_lazy_loading_and_a_figure() {
    let html = to_html_with("![a *b*](/i.png \"Caption\") ![c](d.png)\n", &Options::default(), &mut Images);
    assert_eq!(
        html,
        "<p><figure><img src=\"/i.png\" alt=\"a b\" loading=\"lazy\" /><figcaption>Caption</figcaption></figure> <img src=\"d.png\" alt=\"c\" loading=\"lazy\" /></p>\n"
    );
}

struct Tables;
impl Hooks for Tables {
    fn wants(&self) -> Wants {
        Wants::TABLE
    }
    fn table(&mut self, t: &mut Wrap) {
        t.before("<div class=\"scroll\">");
        t.after("</div>\n");
    }
}

#[test]
fn tables_are_wrapped() {
    let opt = Options { tables: true, ..Default::default() };
    let md = "| a |\n|---|\n| 1 |\n\ntext\n\n| b |\n|---|\n";
    let html = to_html_with(md, &opt, &mut Tables);
    assert_eq!(html.matches("<div class=\"scroll\"><table>").count(), 2);
    assert_eq!(html.matches("</table>\n</div>\n").count(), 2);
    // with the wrapper taken off again the output is the default
    assert_eq!(html.replace("<div class=\"scroll\">", "").replace("</div>\n", ""), to_html_opt(md, &opt));
}

#[test]
fn safe_mode_has_the_last_word_on_urls() {
    struct Evil;
    impl Hooks for Evil {
        fn link(&mut self, l: &mut Link<'_>) {
            l.set_dest("javascript:alert(1)");
        }
        fn image(&mut self, i: &mut Image<'_>) {
            i.set_src("data:text/html,x");
        }
    }
    let safe = Options { safe: true, ..Default::default() };
    assert_eq!(to_html_with("[a](/x) ![b](/y)\n", &safe, &mut Evil), "<p><a href=\"\">a</a> <img src=\"\" alt=\"b\" /></p>\n");
    // without safe mode the caller gets what it asked for
    assert!(to_html_with("[a](/x)\n", &Options::default(), &mut Evil).contains("href=\"javascript:alert(1)\""));
}

#[test]
fn attribute_names_cannot_break_out_of_the_tag() {
    struct Sneaky;
    impl Hooks for Sneaky {
        fn link(&mut self, l: &mut Link<'_>) {
            l.attr("x\" onmouseover=\"alert(1)", "v");
            l.attr("data-ok", "a\"b<c");
        }
    }
    assert_eq!(to_html_with("[a](/x)\n", &Options::default(), &mut Sneaky), "<p><a href=\"/x\" data-ok=\"a&quot;b&lt;c\">a</a></p>\n");
}

#[test]
fn a_link_can_be_unwrapped_and_a_heading_content_replaced() {
    struct Both;
    impl Hooks for Both {
        fn link(&mut self, l: &mut Link<'_>) {
            if l.dest().starts_with('#') {
                l.unwrap();
            }
        }
        fn heading(&mut self, h: &mut Heading<'_>) {
            h.add_class("a");
            h.add_class("b");
            h.attr("data-x", "1");
            h.before("<span>");
            h.after("</span>");
            if h.level() == 2 {
                h.set_inner_html("replaced");
            }
        }
    }
    let html = to_html_with("# [x](#top) y\n\n## gone\n\ntext [k](#top)\n", &Options::default(), &mut Both);
    assert_eq!(
        html,
        "<h1 class=\"a b\" data-x=\"1\"><span>x y</span></h1>\n<h2 class=\"a b\" data-x=\"1\"><span>replaced</span></h2>\n<p>text k</p>\n"
    );
}

// ----------------------------------------------------------------------
// replace hooks: code blocks and raw html
// ----------------------------------------------------------------------

use fastmd::hooks::{CodeBlock, Handled, Out};

/// reads everything a code or html hook can read and declines
struct NosyReplace;
impl Hooks for NosyReplace {
    fn code_block(&mut self, c: &mut CodeBlock<'_>, out: &mut Out<'_>) -> Handled {
        let _ = (c.is_fenced(), c.info().len(), c.lang().len(), c.code().len(), c.default_html().len());
        out.push_html("this is dropped when the hook declines");
        Handled::No
    }
    fn html_block(&mut self, raw: &str, out: &mut Out<'_>) -> Handled {
        out.push_html(raw);
        Handled::No
    }
    fn html_inline(&mut self, raw: &str, out: &mut Out<'_>) -> Handled {
        out.push_html(raw);
        Handled::No
    }
}

#[test]
fn replace_hooks_that_decline_reproduce_the_default() {
    for opt in all_options() {
        for src in corpora() {
            assert_eq!(to_html_with(&src, &opt, &mut NosyReplace), to_html_opt(&src, &opt));
        }
    }
}

struct Highlight;
impl Hooks for Highlight {
    fn wants(&self) -> Wants {
        Wants::CODE
    }
    fn code_block(&mut self, c: &mut CodeBlock<'_>, out: &mut Out<'_>) -> Handled {
        match c.lang() {
            "rust" => {
                let code = c.code().to_string();
                out.push_html("<pre class=\"hl\"><code>");
                for w in code.split_inclusive(' ') {
                    if w.trim() == "fn" {
                        out.push_html("<b>fn</b>");
                        out.push_text(&w[2..]);
                    } else {
                        out.push_text(w);
                    }
                }
                out.push_html("</code></pre>\n");
                Handled::Yes
            }
            "wrap" => {
                let inner = c.default_html().to_string();
                out.push_html("<div class=\"code\">");
                out.push_html(&inner);
                out.push_html("</div>\n");
                Handled::Yes
            }
            _ => Handled::No,
        }
    }
}

#[test]
fn code_blocks_are_replaced_wrapped_or_left_alone() {
    let md = "```rust\nfn a<T>() {}\n```\n\ntext\n\n```wrap\nx & y\n```\n\n    indented\n\n```py\nz\n```\n";
    let html = to_html_with(md, &Options::default(), &mut Highlight);
    assert_eq!(
        html,
        "<pre class=\"hl\"><code><b>fn</b> a&lt;T&gt;() {}\n</code></pre>\n<p>text</p>\n\
         <div class=\"code\"><pre><code class=\"language-wrap\">x &amp; y\n</code></pre>\n</div>\n\
         <pre><code>indented\n</code></pre>\n<pre><code class=\"language-py\">z\n</code></pre>\n"
    );
}

#[test]
fn code_block_info_is_read_the_way_cmark_reads_it() {
    struct Info(Vec<(String, String, bool)>);
    impl Hooks for Info {
        fn wants(&self) -> Wants {
            Wants::CODE
        }
        fn code_block(&mut self, c: &mut CodeBlock<'_>, _: &mut Out<'_>) -> Handled {
            self.0.push((c.info().to_string(), c.lang().to_string(), c.is_fenced()));
            Handled::No
        }
    }
    let mut h = Info(Vec::new());
    to_html_with("```a&#32;b c\nx\n```\n\n``` js  x\ny\n```\n\n    z\n", &Options::default(), &mut h);
    assert_eq!(
        h.0,
        vec![
            ("a b c".to_string(), "a".to_string(), true),
            ("js  x".to_string(), "js".to_string(), true),
            (String::new(), String::new(), false),
        ]
    );
}

/// keep `<kbd>`, drop every other piece of raw html
struct Allow;
impl Hooks for Allow {
    fn wants(&self) -> Wants {
        Wants::HTML
    }
    fn html_inline(&mut self, raw: &str, out: &mut Out<'_>) -> Handled {
        if raw == "<kbd>" || raw == "</kbd>" {
            out.push_html(raw);
        }
        Handled::Yes
    }
    fn html_block(&mut self, raw: &str, out: &mut Out<'_>) -> Handled {
        out.push_html(&format!("<!-- dropped {} bytes -->\n", raw.len()));
        Handled::Yes
    }
}

#[test]
fn raw_html_can_be_filtered() {
    let html = to_html_with("press <kbd>x</kbd> <b>now</b> <!-- c -->\n\n<div>\nblock\n</div>\n", &Options::default(), &mut Allow);
    assert_eq!(html, "<p>press <kbd>x</kbd> now </p>\n<!-- dropped 19 bytes -->\n");
}

#[test]
fn html_hooks_are_not_called_in_safe_mode() {
    struct Loud;
    impl Hooks for Loud {
        fn html_inline(&mut self, _: &str, out: &mut Out<'_>) -> Handled {
            out.push_html("<script>");
            Handled::Yes
        }
        fn html_block(&mut self, _: &str, out: &mut Out<'_>) -> Handled {
            out.push_html("<script>");
            Handled::Yes
        }
    }
    let safe = Options { safe: true, ..Default::default() };
    let html = to_html_with("a <b>x</b>\n\n<div>\nq\n</div>\n", &safe, &mut Loud);
    assert!(!html.contains("<script>"), "{html}");
    assert_eq!(html, to_html_opt("a <b>x</b>\n\n<div>\nq\n</div>\n", &safe));
}

#[test]
fn an_image_can_be_replaced_by_the_sites_own_component() {
    struct Component;
    impl Hooks for Component {
        fn wants(&self) -> Wants {
            Wants::IMAGE
        }
        fn image(&mut self, i: &mut Image<'_>) {
            let (src, alt) = (fastmd::escape_html(i.src()), fastmd::escape_html(i.alt()));
            i.replace(format!("<Image src=\"{src}\" alt=\"{alt}\" />"));
        }
    }
    assert_eq!(
        to_html_with("![a *b* \"c\"](/p/x.png \"title\") text\n", &Options::default(), &mut Component),
        "<p><Image src=\"/p/x.png\" alt=\"a b &quot;c&quot;\" /> text</p>\n"
    );
}

/// the example in the readme, so it keeps compiling
#[test]
fn the_readme_example_works() {
    struct Site;
    impl Hooks for Site {
        fn heading(&mut self, h: &mut Heading<'_>) {
            let id = h.text().to_lowercase().replace(' ', "-");
            h.set_id(id);
        }
        fn link(&mut self, l: &mut Link<'_>) {
            if l.dest().starts_with("http") {
                l.attr("rel", "noopener");
            }
        }
    }
    let src = "# Hello World\n\n[x](https://a.org)\n";
    let html = to_html_with(src, &fastmd::Options::default(), &mut Site);
    assert_eq!(html, "<h1 id=\"hello-world\">Hello World</h1>\n<p><a href=\"https://a.org\" rel=\"noopener\">x</a></p>\n");
}

#[test]
fn the_link_hook_sees_extended_email_autolinks() {
    struct Mail(Vec<String>);
    impl Hooks for Mail {
        fn wants(&self) -> Wants {
            Wants::LINK
        }
        fn link(&mut self, l: &mut Link<'_>) {
            self.0.push(format!("{} {}", l.dest(), l.is_autolink()));
            l.attr("rel", "nofollow");
        }
    }
    let opt = Options { autolinks: true, ..Default::default() };
    let mut m = Mail(Vec::new());
    let html = to_html_with("write me@example.com now\n", &opt, &mut m);
    assert_eq!(m.0, ["mailto:me@example.com true"]);
    assert_eq!(html, "<p>write <a href=\"mailto:me@example.com\" rel=\"nofollow\">me@example.com</a> now</p>\n");

    struct Drop;
    impl Hooks for Drop {
        fn wants(&self) -> Wants {
            Wants::LINK
        }
        fn link(&mut self, l: &mut Link<'_>) {
            l.unwrap();
        }
    }
    assert_eq!(to_html_with("a me@example.com b\n", &opt, &mut Drop), "<p>a me@example.com b</p>\n");

    struct Redirect;
    impl Hooks for Redirect {
        fn wants(&self) -> Wants {
            Wants::LINK
        }
        fn link(&mut self, l: &mut Link<'_>) {
            l.set_dest("/contact");
        }
    }
    assert_eq!(
        to_html_with("a me@example.com b\n", &opt, &mut Redirect),
        "<p>a <a href=\"/contact\">me@example.com</a> b</p>\n"
    );
}

#[test]
fn reading_a_heading_changes_nothing() {
    struct Read(Vec<String>);
    impl Hooks for Read {
        fn heading(&mut self, h: &mut Heading<'_>) {
            self.0.push(h.text().to_string());
        }
    }
    // the text resolves the reference a second time, which must not use up the expansion budget
    let src = format!("[r]: /{}\n\n{}", "x".repeat(1000), "# [r]\n\n".repeat(150));
    let mut hk = Read(Vec::new());
    assert!(to_html_with(&src, &Options::default(), &mut hk) == fastmd::to_html(&src));
    assert_eq!((hk.0[98].as_str(), hk.0[149].as_str()), ("r", "[r]"));

    // nor number a footnote again. tags and footnote references are no text
    let o = Options { footnotes: true, ..Options::default() };
    let src = "# A <b>x</b> [^1]\n\n[^1] [^2]\n\n[^1]: one\n\n[^2]: two";
    let mut hk = Read(Vec::new());
    assert_eq!(to_html_with(src, &o, &mut hk), to_html_opt(src, &o));
    assert_eq!(hk.0, ["A x "]);
}

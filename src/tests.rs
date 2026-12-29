use super::to_html;

#[track_caller]
fn check(md: &str, want: &str) {
    assert_eq!(to_html(md).trim(), want.trim());
}

#[test]
fn paragraphs() {
    check("hello world", "<p>hello world</p>");
    check("one\n\ntwo", "<p>one</p>\n<p>two</p>");
    check("a & b < c", "<p>a &amp; b &lt; c</p>");
}

#[test]
fn headings() {
    check("# Hi", "<h1>Hi</h1>");
    check("### Deep **bold** ##", "<h3>Deep <strong>bold</strong></h3>");
}

#[test]
fn code() {
    check("```\nlet x = 1 < 2;\n```", "<pre><code>let x = 1 &lt; 2;\n</code></pre>");
    check("```rust\nfn main() {}\n```",
          "<pre><code class=\"language-rust\">fn main() {}\n</code></pre>");
    check("    indented", "<pre><code>indented\n</code></pre>");
    check("use `code` here", "<p>use <code>code</code> here</p>");
}

#[test]
fn emphasis() {
    check("*em*", "<p><em>em</em></p>");
    check("**strong**", "<p><strong>strong</strong></p>");
    check("***both***", "<p><em><strong>both</strong></em></p>");
    check("a * b * c", "<p>a * b * c</p>");
    check("snake_case_word", "<p>snake_case_word</p>");
    // a control byte is neither whitespace nor punctuation (cmark's ispunct is
    // only the printable ranges), so a `_` run may not close in front of one
    check("_>_\u{1}", "<p>_&gt;_\u{1}</p>");
    check("_a_\u{1}", "<p>_a_\u{1}</p>");
    // `*` carries no such extra condition, and a real punctuation byte closes
    check("*a*\u{1}", "<p><em>a</em>\u{1}</p>");
    check("_a_!", "<p><em>a</em>!</p>");
}

#[test]
fn links() {
    check("[text](url)", "<p><a href=\"url\">text</a></p>");
    check("![alt](img.png)", "<p><img src=\"img.png\" alt=\"alt\" /></p>");
    check("[t](u \"title\")", "<p><a href=\"u\" title=\"title\">t</a></p>");
    check("<https://x.com>", "<p><a href=\"https://x.com\">https://x.com</a></p>");
    // cmark's URL encoder percent-encodes both pointy brackets: a bare
    // destination may hold a `>` (`[d]:>`), a wrapped one a `<` after a `\`
    check("[d]\n\n[d]:>", "<p><a href=\"%3E\">d</a></p>");
    check("[a](x>y)", "<p><a href=\"x%3Ey\">a</a></p>");
    check("[a](<a\\<b>)", "<p><a href=\"a%3Cb\">a</a></p>");
}

#[test]
fn emphasis_next_to_combining_marks() {
    // a decomposed accent, a variation selector, Thai, Devanagari, a joiner: none is punctuation
    for w in ["cafe\u{301}", "\u{2764}\u{fe0f}", "\u{e17}\u{e35}\u{e48}", "\u{939}\u{93f}\u{928}\u{94d}", "a\u{200d}"] {
        check(&format!("**{w}**s"), &format!("<p><strong>{w}</strong>s</p>"));
    }
    // punctuation and symbols are, so these stay as they are
    for w in ["\u{2764}", "\u{20ac}", "\u{3002}", "\u{201d}"] {
        check(&format!("**{w}**s"), &format!("<p>**{w}**s</p>"));
    }
    // a line separator and a vertical tab are no whitespace to cmark, the ideographic space is
    check("*\u{2028}*", "<p><em>\u{2028}</em></p>");
    check("x *\u{b}*", "<p>x <em>\u{b}</em></p>");
    check("*\u{3000}*", "<p>*\u{3000}*</p>");
}

#[test]
fn email_autolinks_follow_the_spec() {
    let long = "a".repeat(63);
    for ok in ["a@b", "foo+special@Bar.baz-bar0.com", "a.!#$%&'*+/=?^_`{|}~-@b.c", &format!("a@{long}.{long}")] {
        assert!(to_html(&format!("<{ok}>")).starts_with("<p><a href=\"mailto:"), "{ok}");
    }
    for bad in ["@", "@handle", "a@", "a@b,c", "a@-b.c", "a@b-.c", "a@b..c", "a@b.", "a@b@c", "a(b)@c", "a@b_c", "\u{e9}@b", &format!("a@{long}a")] {
        assert_eq!(to_html(&format!("<{bad}>")), format!("<p>&lt;{bad}&gt;</p>\n"), "{bad}");
    }
}

#[test]
fn attribute_names_may_hold_dots() {
    check("x <a v-on:click.prevent=\"go\">y</a>", "<p>x <a v-on:click.prevent=\"go\">y</a></p>");
    check("<a b.c>", "<a b.c>");
    check("x <a .b> y", "<p>x &lt;a .b&gt; y</p>");
}

#[test]
fn a_bracket_ends_the_label_after_a_reference() {
    check("[foo][bar[baz]]\n\n[foo]: /u", "<p><a href=\"/u\">foo</a>[bar[baz]]</p>");
    check("[r][[]]\n\n[r]: /u", "<p><a href=\"/u\">r</a>[[]]</p>");
    check("![r][x [c]]\n\n[r]: /u", "<p><img src=\"/u\" alt=\"r\" />[x [c]]</p>");
    // escaped it is part of the label
    check("[r][x\\[c]\n\n[x\\[c]: /u", "<p><a href=\"/u\">r</a></p>");
    // a blank second label is a collapsed reference
    check("[c][ ]\n\n[c]: /u", "<p><a href=\"/u\">c</a></p>");
}

#[test]
fn a_byte_order_mark_is_not_text() {
    check("\u{feff}# hi", "<h1>hi</h1>");
    let o = crate::Options { front_matter: true, ..Default::default() };
    assert_eq!(crate::to_html_opt("\u{feff}---\na: 1\n---\n# x", &o), "<h1>x</h1>\n");
    // only the first one, and only in front
    check("\u{feff}\u{feff}# hi", "<p>\u{feff}# hi</p>");
    check("a\u{feff}", "<p>a\u{feff}</p>");
}

#[test]
fn references_cost_their_decoded_size() {
    let s = format!("[r]: /{}\n\n{}", "&amp;".repeat(999), "[r]\n\n".repeat(150));
    assert_eq!(to_html(&s).matches("<a href").count(), 100);
}

#[test]
fn lists() {
    check("- a\n- b", "<ul>\n<li>a</li>\n<li>b</li>\n</ul>");
    check("1. a\n2. b", "<ol>\n<li>a</li>\n<li>b</li>\n</ol>");
    check("3. a", "<ol start=\"3\">\n<li>a</li>\n</ol>");
    check("- a\n  - b", "<ul>\n<li>a\n<ul>\n<li>b</li>\n</ul>\n</li>\n</ul>");
    check(
        "- **x**\n\n- y",
        "<ul>\n<li>\n<p><strong>x</strong></p>\n</li>\n<li>\n<p>y</p>\n</li>\n</ul>",
    );
}

#[test]
fn quotes_and_rules() {
    check("> quoted\n> more", "<blockquote>\n<p>quoted\nmore</p>\n</blockquote>");
    check("---", "<hr />");
    check("* * *", "<hr />");
}

#[test]
fn hard_breaks_and_escapes() {
    check("a  \nb", "<p>a<br />\nb</p>");
    check(r"\*not em\*", "<p>*not em*</p>");
    // the break needs two SPACES right before the newline: trailing tabs are
    // trimmed like spaces, but a tab next to the newline breaks the space run
    check("a\t  \nb", "<p>a<br />\nb</p>");
    check("a  \t\nb", "<p>a\nb</p>");
    check("a \t \nb", "<p>a\nb</p>");
    check("a\t\t\nb", "<p>a\nb</p>");
    check("a\tx\t\nb", "<p>a\tx\nb</p>");
}

// ---- regressions found in review, kept as tests ----

#[test]
fn utf8_survives_the_fast_paths() {
    check("café & bar", "<p>café &amp; bar</p>");
    check("Grüße <3", "<p>Grüße &lt;3</p>");
    check("**日本** x", "<p><strong>日本</strong> x</p>");
    check("a é b\n\n*é*", "<p>a é b</p>\n<p><em>é</em></p>");
}

#[test]
fn nul_becomes_replacement_char() {
    // spec 2.3 insecure characters
    check("a\0b", "<p>a\u{FFFD}b</p>");
    check("\0", "<p>\u{FFFD}</p>");
}

#[test]
fn crlf_input() {
    // line endings normalize to \n, so no \r ever reaches the output
    check("---\r\n", "<hr />");
    check("a\r\nb", "<p>a\nb</p>");
    check("x\r\n\r\ny", "<p>x</p>\n<p>y</p>");
    check("```\r\na\r\n```\r\n", "<pre><code>a\n</code></pre>\n");
    check("a\\\r\nb", "<p>a<br />\nb</p>");
    check("a\rb", "<p>a\nb</p>"); // lone CR is a line ending too
}

#[test]
fn a_late_cr_or_nul_renders_as_if_normalized_first() {
    // wherever a \r or NUL sits (late, in a fence, in front matter, where it
    // moves the end of the front matter) the output must match the input
    // normalized up front
    let blocks = "# h\n\n> q\n- a\n  - b\n\n```\ncode\n```\n\n[r]: /u\n\npara [r]\n";
    let docs = [
        format!("{blocks}tail\r\nend"),
        format!("{blocks}```\na\rb\n```\n"),
        format!("{blocks}x\0y\n"),
        format!("{blocks}\r"),
        format!("---\ntitle: a\r---\nb\n---\n{blocks}"),
        format!("---\nt\0\n---\n{blocks}"),
        format!("---\r\nt: 1\r\n---\r\n{blocks}"),
        format!("---\nt: 1\n---\n{blocks}z\rz"),
    ];
    for fm in [false, true] {
        let opt = crate::Options { front_matter: fm, ..crate::Options::default() };
        for d in &docs {
            let norm = String::from_utf8(crate::normalize(d.as_bytes())).unwrap();
            assert_eq!(crate::to_html_opt(d, &opt), crate::to_html_opt(&norm, &opt), "front_matter {fm} doc {d:?}");
        }
    }
}

#[test]
fn strikethrough_counts() {
    // ~~ is a deliberate GFM extension; unmatched runs stay literal
    check("~~x~~", "<p><del>x</del></p>");
    check("approx ~~ 5", "<p>approx ~~ 5</p>");
    check("~one tilde~", "<p>~one tilde~</p>");
    // a tilde fence's info string may contain tildes (only backtick
    // fences forbid backticks), and ~~~ alone is a fence, not a delim
    check("~~~fence~~~\nx\n~~~", "<pre><code class=\"language-fence~~~\">x\n</code></pre>");
    check("~~~\nx\n~~~", "<pre><code>x\n</code></pre>");
}

#[test]
fn lazy_marker_never_leaks_or_eats() {
    check("a\n\x01# b", "<p>a\n\u{01}# b</p>");
    // a type-7 html block inside a quote is not lazily continued: the
    // plain text line ends the quote (cmark agrees)
    check("> <span>\nfoo", "<blockquote>\n<span>\n</blockquote>\n<p>foo</p>");
    check("> a\n\n> b", "<blockquote>\n<p>a</p>\n</blockquote>\n<blockquote>\n<p>b</p>\n</blockquote>");
}

#[test]
fn defs_inside_html_or_code_are_not_definitions() {
    // the lazy reference pre-scan must approximate the block structure closely
    // enough that cmark and we agree
    check(
        "[foo]\n\n<div>\n[foo]: /x\n</div>\n",
        "<p>[foo]</p>\n<div>\n[foo]: /x\n</div>",
    );
    check(
        "[foo]\n\n<!--\n[foo]: /y\n-->\n",
        "<p>[foo]</p>\n<!--\n[foo]: /y\n-->",
    );
    check(
        "[foo]\n\n> ```\n> [foo]: /z\n> ```\n",
        "<p>[foo]</p>\n<blockquote>\n<pre><code>[foo]: /z\n</code></pre>\n</blockquote>",
    );
    // but a one-line html block is *closed* by its own line: the terminator may
    // sit on the line that opens it, so the definitions under it are definitions
    // - the common README shape below
    check(
        "See [docs] and [api].\n\n<!-- links -->\n[docs]: https://e.com/d\n[api]: https://e.com/a\n",
        "<p>See <a href=\"https://e.com/d\">docs</a> and <a href=\"https://e.com/a\">api</a>.</p>\n<!-- links -->",
    );
    // every html block type that can close on its opening line
    check("[y]\n\n<script>x</script>\n[y]: /u", "<p><a href=\"/u\">y</a></p>\n<script>x</script>");
    check("[y]\n\n<?php ?>\n[y]: /u", "<p><a href=\"/u\">y</a></p>\n<?php ?>");
    check("[y]\n\n<!A>\n[y]: /u", "<p><a href=\"/u\">y</a></p>\n<!A>");
    check(
        "[y]\n\n<![CDATA[x]]>\n[y]: /u",
        "<p><a href=\"/u\">y</a></p>\n<![CDATA[x]]>",
    );
    // a bare open tag is type 6, which runs to the next blank line, so
    // it keeps hiding the definition under it
    check("[y]\n\n<x y=1>\n[y]: /u", "<p>[y]</p>\n<x y=1>\n[y]: /u");
    // and the ones that stay open still hide what follows them
    check(
        "[y]\n\n<div>\n[y]: /u\n</div>",
        "<p>[y]</p>\n<div>\n[y]: /u\n</div>",
    );
    // raw html is passed through as written, unclosed and all, exactly
    // as cmark renders it
    check(
        "[y]\n\n> <div>\n> [y]: /u",
        "<p>[y]</p>\n<blockquote>\n<div>\n[y]: /u\n</blockquote>",
    );
    // a comment that opens and closes inside a container, too
    check(
        "[y]\n\n> <!-- x -->\n> [y]: /u",
        "<p><a href=\"/u\">y</a></p>\n<blockquote>\n<!-- x -->\n</blockquote>",
    );
    // an html block interrupts the paragraph above it, so a definition
    // right after the closing line is one
    check(
        "a\n<!-- x -->\n[y]: /u\n\n[y]",
        "<p>a</p>\n<!-- x -->\n<p><a href=\"/u\">y</a></p>",
    );
    // a comment that does not close on its own line keeps hiding the
    // definition, and a definition on the same line as the comment is
    // paragraph text
    check("[y]\n\n<!-- x\n[y]: /u\n-->", "<p>[y]</p>\n<!-- x\n[y]: /u\n-->");
    check("[y]\n\n<!-- x --> [y]: /u", "<p>[y]</p>\n<!-- x --> [y]: /u");
    // the other html block types: the scan tested `rest.first()` for `?` and
    // `!` while rest always starts with `<`, so those branches were dead and it
    // collected the definitions *inside* PI, CDATA and declaration blocks
    check("[x]\n\n<?\n[x]: /u\n?>", "<p>[x]</p>\n<?\n[x]: /u\n?>");
    check(
        "[x]\n\n<![CDATA[\n[x]: /u\n]]>",
        "<p>[x]</p>\n<![CDATA[\n[x]: /u\n]]>",
    );
    // a declaration ends at its `>`, so `<!DOCTYPE html>` is complete
    // on its own line and the definition under it counts
    check(
        "[x]\n\n<!DOCTYPE html>\n[x]: /u",
        "<p><a href=\"/u\">x</a></p>\n<!DOCTYPE html>",
    );
    // and a one-line PI or declaration closes itself, so the definition
    // after it is a definition
    check("[x]\n\n<? x ?>\n[x]: /u", "<p><a href=\"/u\">x</a></p>\n<? x ?>");
    check("[x]\n\n<!A>\n[x]: /u", "<p><a href=\"/u\">x</a></p>\n<!A>");
    check(
        "[x]\n\n<![CDATA[x]]>\n[x]: /u",
        "<p><a href=\"/u\">x</a></p>\n<![CDATA[x]]>",
    );
    // a type-1 block closes on its own line too, and an html block
    // interrupts the paragraph above it inside a container as well
    check(
        "[x]\n\n<script>y</script>\n[x]: /u",
        "<p><a href=\"/u\">x</a></p>\n<script>y</script>",
    );
    check(
        "[x]\n\n> <?\n> [x]: /u\n> ?>",
        "<p>[x]</p>\n<blockquote>\n<?\n[x]: /u\n?>\n</blockquote>",
    );
    // a real definition still resolves, forward included
    check("[foo]\n\n[foo]: /u\n", "<p><a href=\"/u\">foo</a></p>");
    // a definition inside a list item is consumed like any other, so a one-line
    // item that is only a definition renders empty (the fast path must not print it)
    check(
        "- [y]: /u\n\n[y]",
        "<ul>\n<li></li>\n</ul>\n<p><a href=\"/u\">y</a></p>",
    );
    check(
        "- a\n\n  [y]: /u\n\n[y]",
        "<ul>\n<li>a</li>\n</ul>\n<p><a href=\"/u\">y</a></p>",
    );
    check(
        "- [y]: /u\n- b\n\n[y]",
        "<ul>\n<li></li>\n<li>b</li>\n</ul>\n<p><a href=\"/u\">y</a></p>",
    );
}

#[test]
fn definitions_on_continuation_lines_are_not_definitions() {
    // a definition cannot interrupt a paragraph, and the line under a list or
    // blockquote marker continues the paragraph that marker opened
    check(
        "- a\n  [y]: /u\n\n[y]",
        "<ul>\n<li>a\n[y]: /u</li>\n</ul>\n<p>[y]</p>",
    );
    check(
        "- a\n[y]: /u\n\n[y]",
        "<ul>\n<li>a\n[y]: /u</li>\n</ul>\n<p>[y]</p>",
    );
    check(
        "1. a\n   [y]: /u\n\n[y]",
        "<ol>\n<li>a\n[y]: /u</li>\n</ol>\n<p>[y]</p>",
    );
    check(
        "> a\n> [y]: /u\n\n[y]",
        "<blockquote>\n<p>a\n[y]: /u</p>\n</blockquote>\n<p>[y]</p>",
    );
    check(
        "> > a\n> > [y]: /u\n\n[y]",
        "<blockquote>\n<blockquote>\n<p>a\n[y]: /u</p>\n</blockquote>\n\
         </blockquote>\n<p>[y]</p>",
    );
    check(
        "- - a\n  [y]: /u\n\n[y]",
        "<ul>\n<li>\n<ul>\n<li>a\n[y]: /u</li>\n</ul>\n</li>\n</ul>\n<p>[y]</p>",
    );
    check(
        "- a\n  [y]: /u\n  [z]: /v\n\n[y][z]",
        "<ul>\n<li>a\n[y]: /u\n[z]: /v</li>\n</ul>\n<p>[y][z]</p>",
    );
    // four spaces of indent in front of a block marker makes the line a lazy
    // continuation, not a block start: the paragraph above stays open and the
    // definition under it is paragraph text
    check(
        "p\n    > q\n[y]: /u\n\n[y]",
        "<p>p\n&gt; q\n[y]: /u</p>\n<p>[y]</p>",
    );
    check(
        "p\n    - x\n[y]: /u\n\n[y]",
        "<p>p\n- x\n[y]: /u</p>\n<p>[y]</p>",
    );
    // a whitespace-only line is not a lazy continuation: it ends the paragraph,
    // so the definition under it is a definition
    check("[y]\n    \n[y]:*", "<p><a href=\"*\">y</a></p>");
    // the lazy test measures *visual* columns: a tab is four columns of indent
    // in one byte, so a byte offset there lets a block start the spec forbids
    check(
        "\x03- \n\t> <!-- x -->\n[y]: /u#\n",
        "<p>\x03-\n&gt; <!-- x -->\n[y]: /u#</p>",
    );
    // and it measures against the container's content column: four spaces
    // inside an item whose content starts at column 2 is still item content
    check(
        "- [y]\n    >[y]:*",
        "<ul>\n<li><a href=\"*\">y</a>\n<blockquote>\n</blockquote>\n</li>\n</ul>",
    );
    // three levels deep, where a missed forward reference is most visible: the
    // definition is a lazy continuation of the innermost item's paragraph
    check(
        "- * - c\n[x]:]",
        "<ul>\n<li>\n<ul>\n<li>\n<ul>\n<li>c\n[x]:]</li>\n</ul>\n</li>\n\
         </ul>\n</li>\n</ul>",
    );
    // and the lines that really are definitions still are
    check(
        "- a\n\n  [y]: /u\n\n[y]",
        "<ul>\n<li>a</li>\n</ul>\n<p><a href=\"/u\">y</a></p>",
    );
    // a quote whose only content is a definition renders as an empty
    // blockquote, which is what cmark does with it too
    check(
        "> a\n\n> [y]: /u\n\n[y]",
        "<blockquote>\n<p>a</p>\n</blockquote>\n<blockquote>\n</blockquote>\n\
         <p><a href=\"/u\">y</a></p>",
    );
    check(
        "> - a\n>\n>   [y]: /u\n\n[y]",
        "<blockquote>\n<ul>\n<li>a</li>\n</ul>\n</blockquote>\n\
         <p><a href=\"/u\">y</a></p>",
    );
}

#[test]
fn emphasis_across_image_boundaries_in_links() {
    // badge syntax: an image inside a link is opaque to the link's emphasis
    // pass, so delimiters inside its alt never pair with delimiters outside
    check("[![*a](i) b*](u)", "<p><a href=\"u\"><img src=\"i\" alt=\"*a\" /> b*</a></p>");
    check("**[![**a](i)**](u)", "<p>**<a href=\"u\"><img src=\"i\" alt=\"**a\" />**</a></p>");
    check("![*a![*a](u)*](u)*", "<p><img src=\"u\" alt=\"a*a\" />*</p>");
    check(
        "> [![badge *beta](b.svg) docs*](u)",
        "<blockquote>\n<p><a href=\"u\"><img src=\"b.svg\" alt=\"badge *beta\" /> docs*</a></p>\n</blockquote>",
    );
    // the same opacity had a hole: the child-range pointer was shared between
    // searches, so the first walk popped it and the next closer paired across
    // the boundary, eating alt text and closing an <em> that never opened
    check(
        "[![_a](i) b*_](u)",
        "<p><a href=\"u\"><img src=\"i\" alt=\"_a\" /> b*_</a></p>",
    );
    check(
        "[*![*]()***]()",
        "<p><a href=\"\"><em><img src=\"\" alt=\"*\" /></em>**</a></p>",
    );
    check("![[*]()_*]()", "<p><img src=\"\" alt=\"*_*\" /></p>");
    // a mixed `*_` run is what made the stray tag show up: the closer
    // has to be one character type while the alt holds the other
    check(
        "[![a_](i) b*_](u)",
        "<p><a href=\"u\"><img src=\"i\" alt=\"a_\" /> b*_</a></p>",
    );
    check(
        "[*[_a](i)* b_](u)",
        "<p>[<em><a href=\"i\">_a</a></em> b_](u)</p>",
    );
}

#[test]
fn definitions_at_the_end_of_an_item_do_not_loosen_the_list() {
    // a definition is consumed, so a blank line in front of one separated no two
    // blocks: the list stays tight. it loosens when the blank separates two
    // items, or when real content (even indented code) follows the definition
    check(
        "- a\n\n  [y]: /u\n\n[y]",
        "<ul>\n<li>a</li>\n</ul>\n<p><a href=\"/u\">y</a></p>",
    );
    check(
        "- a\n\n  [y]: /u\n\n- b",
        "<ul>\n<li>\n<p>a</p>\n</li>\n<li>\n<p>b</p>\n</li>\n</ul>",
    );
    check(
        "- a\n\n  [y]: /u\n  text\n\n[y]",
        "<ul>\n<li>\n<p>a</p>\n<p>text</p>\n</li>\n</ul>\n<p><a href=\"/u\">y</a></p>",
    );
    // no blank line between the definition and the line under it: that
    // line is a lazy continuation, so the item does hold two blocks
    check(
        "- a\n\n  [y]: /u\ntext\n\n[y]",
        "<ul>\n<li>\n<p>a</p>\n<p>text</p>\n</li>\n</ul>\n<p><a href=\"/u\">y</a></p>",
    );
    // four columns past the content column is indented code, not a
    // definition, so the item really does have a second block
    check(
        "- a\n\n      [y]: /u\n\n[y]",
        "<ul>\n<li>\n<p>a</p>\n<pre><code>[y]: /u\n</code></pre>\n</li>\n</ul>\n<p>[y]</p>",
    );
    // a definition whose destination is on the next line counts too,
    // and so do several definitions in a row
    check(
        "- a\n\n  [y]:\n  /u\n\n[y]",
        "<ul>\n<li>a</li>\n</ul>\n<p><a href=\"/u\">y</a></p>",
    );
    check(
        "- a\n\n  [y]: /u\n\n  [z]: /v\n\n[y][z]",
        "<ul>\n<li>a</li>\n</ul>\n<p><a href=\"/v\">y</a></p>",
    );
    // an ordered marker's wider content column is still the content
    // column, not four spaces of code
    check(
        "1.  a\n\n    [y]: /u\n\n[y]",
        "<ol>\n<li>a</li>\n</ol>\n<p><a href=\"/u\">y</a></p>",
    );
}

#[test]
fn emphasis_pairs_never_cross_a_matched_pair() {
    // once a pair matches, its opener and everything up to the closer leave the
    // parent's delimiter stack (cmark moves those nodes into the emphasis node).
    // a run that closes one pair and opens another must keep its hop target
    check("*__***]*__", "<p><em>__</em>*<em>]</em>__</p>");
    check(
        "***>**__**!**__",
        "<p><em><strong>&gt;</strong>__</em><em>!</em>*__</p>",
    );
    check("_*___(_*", "<p><em>*</em>_<em>(</em>*</p>");
    check("**a*)*a**a**", "<p><em><em>a</em>)*a</em><em>a</em>*</p>");
    // the plain shape of the same rule, and a closer that finds no
    // opener once the pair to its left ate the run it needed
    check("*a***b*__", "<p><em>a</em>*<em>b</em>__</p>");
    check("**a*b**c*", "<p><strong>a*b</strong>c*</p>");
}

#[test]
fn forward_references_resolve_in_deeply_nested_lists() {
    // the lazy definition scan latches once per document, so descending into a
    // copied item buffer must not suppress it: a definition at the bottom of a
    // README resolves from any list depth
    check(
        "- a\n  - b\n    - c [y]\n\n[y]: /u",
        "<ul>\n<li>a\n<ul>\n<li>b\n<ul>\n<li>c <a href=\"/u\">y</a></li>\n</ul>\n</li>\n</ul>\n</li>\n</ul>",
    );
    check(
        "- - - [y]\n\n[y]: /u",
        "<ul>\n<li>\n<ul>\n<li>\n<ul>\n<li><a href=\"/u\">y</a></li>\n</ul>\n</li>\n</ul>\n</li>\n</ul>",
    );
    check(
        "1. 1. 1. [y]\n\n[y]: /u",
        "<ol>\n<li>\n<ol>\n<li>\n<ol>\n<li><a href=\"/u\">y</a></li>\n</ol>\n</li>\n</ol>\n</li>\n</ol>",
    );
    check(
        "> > - [y]\n\n[y]: /u",
        "<blockquote>\n<blockquote>\n<ul>\n<li><a href=\"/u\">y</a></li>\n</ul>\n</blockquote>\n</blockquote>",
    );
}

#[test]
fn paren_titles_and_backslash_breaks() {
    // spec: a (...) title may not contain unescaped parens, so the
    // whole inline tail fails; escapes make it work (cmark agrees)
    check("[a](u (t(x)))", "<p>[a](u (t(x)))</p>");
    check(r"[a](u (t\(x\)))", "<p><a href=\"u\" title=\"t(x)\">a</a></p>");
    check("[foo]: /u (t(x))\n\n[b][foo]\n", "<p>[foo]: /u (t(x))</p>\n<p>[b][foo]</p>");
    // the space before a backslash hard break is content, unlike the
    // two-space break which trims
    check("a \\\nb", "<p>a <br />\nb</p>");
    check("a  \nb", "<p>a<br />\nb</p>");
}

#[test]
fn raw_html_terminators_may_live_on_a_later_line() {
    // cmark scans these across the whole span, not just the line:
    // a soft break does not end a comment, PI or CDATA section
    check("a <!-- b\nc --> d", "<p>a <!-- b\nc --> d</p>");
    check("a <? b\nc ?> d", "<p>a <? b\nc ?> d</p>");
    check("a <![CDATA[ b\nc ]]> d", "<p>a <![CDATA[ b\nc ]]> d</p>");
    // a blank line ends the paragraph, so the construct stays literal
    check("a <!-- b\n\nc d", "<p>a &lt;!-- b</p>\n<p>c d</p>");
    // `<!-->` and `<!--->` are complete (empty) comments on their own,
    // the two special cases cmark's scanner takes before the search
    check("a <!--> b", "<p>a <!--> b</p>");
    check("a <!---> b", "<p>a <!---> b</p>");
    // a cached terminator behind the opener is stale: an earlier construct
    // already passed it, so it must not close this one
    check(
        "a <!-- one --> b --> c <!-- two",
        "<p>a <!-- one --> b --&gt; c &lt;!-- two</p>",
    );
    check("a <?x?> b ?> c <?y", "<p>a <?x?> b ?&gt; c &lt;?y</p>");
    // a declaration's terminator is the first `>` in the span and a line break
    // is just another character before it (spec and cmark agree)
    check("a <!X b\nc>", "<p>a <!X b\nc></p>");
    check("a <!X \nb>", "<p>a <!X \nb></p>");
    check("a <!X \nb\nc> d", "<p>a <!X \nb\nc> d</p>");
    check("_*<!X \n?>", "<p>_*<!X \n?></p>");
    // the blank line still ends the span, so nothing reaches the `>`
    check("a <!X b\n\nc > d", "<p>a &lt;!X b</p>\n<p>c &gt; d</p>");
    check(
        "a<![CDATA[x]]>y]]>b<![CDATA[",
        "<p>a<![CDATA[x]]>y]]&gt;b&lt;![CDATA[</p>",
    );
    check("a<??>?>a<??", "<p>a<??>?&gt;a&lt;??</p>");
    // the cached positions belong to one inline span: a comment in the
    // second paragraph must not inherit the first paragraph's scan
    check(
        "a <!-- x --> b\n\nc <!-- d --> e",
        "<p>a <!-- x --> b</p>\n<p>c <!-- d --> e</p>",
    );
    // and the repeated-unclosed shape must not go quadratic: none of
    // these spans holds a terminator at all, so every later opener has
    // to be answered from the "nothing left" cache
    for shape in [
        "a <!-- ".repeat(12500),
        "a <?".repeat(25000),
        "a <![CDATA[".repeat(12500),
        "a <!X ".repeat(25000),
    ] {
        let t = std::time::Instant::now();
        let _ = to_html(&shape);
        assert!(
            t.elapsed().as_millis() < 500,
            "{} scan went quadratic ({:?})",
            shape[..6].escape_debug(),
            t.elapsed()
        );
    }
}

#[test]
fn control_bytes_in_destinations_survive() {
    // control bytes in a destination are percent-encoded like any other
    check("[a](<\x01b>)", "<p><a href=\"%01b\">a</a></p>");
    check("[c](\x02)", "<p><a href=\"%02\">c</a></p>");
    check("[d](\x01)", "<p><a href=\"%01\">d</a></p>");
    // raw control bytes in text pass through as they did
    check("a\u{3}b", "<p>a\u{3}b</p>");
    // lazy markers still strip, and a literal line-start control byte survives
    check("a\n\x01# b", "<p>a\n\u{1}# b</p>");
    // the lazy marker is 0xFF, which no &str holds, so a lazy continuation that
    // itself begins with a raw control byte keeps it, exactly as cmark renders it
    check("> a\n\x03b", "<blockquote>\n<p>a\n\u{3}b</p>\n</blockquote>");
    check("> a\n\x01b", "<blockquote>\n<p>a\n\u{1}b</p>\n</blockquote>");
    check("> a\n\x02b", "<blockquote>\n<p>a\n\u{2}b</p>\n</blockquote>");
    // a lazy line that starts a block (so it carries a marker) inside a
    // single-paragraph list item must not leave the marker in the output
    check("- a\n  > b\n- c", "<ul>\n<li>a\n<blockquote>\n<p>b</p>\n</blockquote>\n</li>\n<li>c</li>\n</ul>");
}

#[test]
fn tiny_inputs_do_not_panic() {
    // the delim_class overflow needed exactly this shape
    check("*a~~b", "<p>*a~~b</p>");
    for s in ["", "\n", " ", "~", "~~", "*~~_", "_~~*", "[](", "![", ">", "\u{1}", "\u{2}"] {
        let _ = to_html(s);
    }
}

#[test]
fn custom_element_names_still_open_html_blocks() {
    // the type-6 check returned 0 as soon as a block-tag *prefix* (header,
    // table, li, p) was not followed by a delimiter and never tried type 7, so
    // every custom element named after a block tag rendered as paragraph text
    check("<header-nav>\nx", "<header-nav>\nx");
    check("<table-of-contents>\n\nx", "<table-of-contents>\n<p>x</p>");
    check("<pe>\nx", "<pe>\nx");
    check("<p->\nx", "<p->\nx");
    // a type-7 block still cannot interrupt an open paragraph
    check("a\n<header-nav>\nb", "<p>a\n<header-nav>\nb</p>");
    // and cmark's type-1 start condition takes a space, a tab, `>` or end
    // of line after the tag name - never a `/`. `<pre/>` is a self-closing
    // tag, which makes it type 7: a block with no paragraph open, plain
    // text inside one, while `<pre/` and `<pre/ >` are no block at all
    check("<pre/>\nx", "<pre/>\nx");
    check("a\n<pre/>\nb", "<p>a\n<pre/>\nb</p>");
    check("<pre/\nx", "<p>&lt;pre/\nx</p>");
    check("<pre/ >\nx", "<p>&lt;pre/ &gt;\nx</p>");
}

#[test]
fn fence_info_strings_may_not_hold_backticks() {
    // spec 4.5: a backtick fence's info string may not contain a backtick, so
    // "``` t`" is paragraph text. blocks() and the fence closer knew that;
    // starts_block() did not, and an item opening with such a line took the
    // block path and went loose where cmark keeps it tight
    check("- ``` t`", "<ul>\n<li>``` t`</li>\n</ul>");
    check("``` t`\nx", "<p>``` t`\nx</p>");
    // a tilde fence's info string may hold backticks, and a real fence
    // still opens
    check(
        "- ~~~ a`\nx",
        "<ul>\n<li>\n<pre><code class=\"language-a`\"></code></pre>\n</li>\n</ul>\n<p>x</p>",
    );
}

#[test]
fn reference_definitions_in_containers_match_cmark() {
    // a definition that is an item's whole content: blocks() consumes it, so the
    // pre-scan has to collect it too or the forward reference above stays text
    check("[d]\n- [d]: /u", "<p><a href=\"/u\">d</a></p>\n<ul>\n<li></li>\n</ul>");
    check("[d]\n\n1. [d]: /u", "<p><a href=\"/u\">d</a></p>\n<ol>\n<li></li>\n</ol>");
    // the wrapped form, whose destination is on the next line
    check("[d]\n- [d]:\n  /u", "<p><a href=\"/u\">d</a></p>\n<ul>\n<li></li>\n</ul>");
    // a definition inside a comment inside an item is inside the comment, and
    // the block hides it
    check(
        "[d]\n- <!--\n  [d]: /u\n  -->",
        "<p>[d]</p>\n<ul>\n<li>\n<!--\n[d]: /u\n-->\n</li>\n</ul>",
    );
    // the other direction: an unmarked line has left the container, so the
    // block opened inside it no longer hides the definition - only a
    // paragraph pulls a lazy line down into a container
    check(
        "[d]\n> ```\n[d]: /u",
        "<p><a href=\"/u\">d</a></p>\n<blockquote>\n<pre><code></code></pre>\n</blockquote>",
    );
    check(
        "[d]\n><![CDATA[\n[d]:-",
        "<p><a href=\"-\">d</a></p>\n<blockquote>\n<![CDATA[\n</blockquote>",
    );
    // and a definition two columns into an item is item content, not the
    // four-space indented code the column rule would otherwise assume
    check("[d]\n- a\n\n    [d]: /u", "<p><a href=\"/u\">d</a></p>\n<ul>\n<li>a</li>\n</ul>");
    check(
        "[d]\n- a\n\n      [d]: /u",
        "<p>[d]</p>\n<ul>\n<li>\n<p>a</p>\n<pre><code>[d]: /u\n</code></pre>\n</li>\n</ul>",
    );
}

#[test]
fn type1_block_ends_at_any_of_the_four_closing_tags() {
    // cmark's type-1 end condition is `</` plus *any* of script, pre, textarea
    // or style, not only the name that opened the block: `<style` opened is
    // closed by `</pre>`, and `<pre </script>` ends on its own opening line
    check("<pre </script>", "<pre </script>");
    check("<pre\n</script>\nx", "<pre\n</script>\n<p>x</p>");
    check("<style\n</pre>\nx", "<style\n</pre>\n<p>x</p>");
    // with none of the four present the block still runs to the end of the
    // document
    check("<pre\nzzz", "<pre\nzzz");
}

#[test]
fn an_item_that_ends_inside_an_open_html_block_keeps_its_blank_lines() {
    // html blocks of types 1-5 run over blank lines, so the blank line is the
    // block's content when the item ends there (type 6 and 7 end at it)
    check("* <!--\n\n", "<ul>\n<li>\n<!--\n\n</li>\n</ul>");
    check("- <?\n\n", "<ul>\n<li>\n<?\n\n</li>\n</ul>");
    check("1. <!--\n\n", "<ol>\n<li>\n<!--\n\n</li>\n</ol>");
    check("* <pre><!\n\n", "<ul>\n<li>\n<pre><!\n\n</li>\n</ul>");
    check("-\t<!--\n\n", "<ul>\n<li>\n<!--\n\n</li>\n</ul>");
    // inside an inner item, and a closed block or a type-6 block is unchanged
    check("- - <!--\n\n", "<ul>\n<li>\n<ul>\n<li>\n<!--\n\n</li>\n</ul>\n</li>\n</ul>");
    check("* <!-- a -->\n\nx", "<ul>\n<li>\n<!-- a -->\n</li>\n</ul>\n<p>x</p>");
    check("* <div>\n\nx", "<ul>\n<li>\n<div>\n</li>\n</ul>\n<p>x</p>");
}

#[test]
fn a_lazy_line_keeps_its_two_trailing_spaces_as_a_hard_break() {
    // the lazy line is paragraph text like any other: trimming its end threw
    // the break away
    check("> a\nb  \nc", "<blockquote>\n<p>a\nb<br />\nc</p>\n</blockquote>");
    check("- a\nb  \nc", "<ul>\n<li>a\nb<br />\nc</li>\n</ul>");
    // at the end of the paragraph the spaces are still just stripped
    check("> a\nb  ", "<blockquote>\n<p>a\nb</p>\n</blockquote>");
    check("- a\nb  ", "<ul>\n<li>a\nb</li>\n</ul>");
}

#[test]
fn an_indented_marker_under_a_wide_item_is_lazy_text_not_a_setext_underline() {
    // `    -` is 4 columns in, short of the item's content column 5: it cannot
    // be code or a new item while the paragraph is open, so it continues it
    check("  -  a\n    -", "<ul>\n<li>a\n-</li>\n</ul>");
    check("  -  a\n    1.", "<ul>\n<li>a\n1.</li>\n</ul>");
    check("  -  \u{1}\n    -", "<ul>\n<li>\u{1}\n-</li>\n</ul>");
}

#[test]
fn an_empty_item_takes_an_indented_marker_as_a_sibling() {
    // an item whose marker line was empty holds no content, so nothing can nest
    // inside it and a marker at its content column is the next item of the same
    // list: `-\n\n  -` is one list with two empty items
    check("-\n\n  -", "<ul>\n<li></li>\n<li></li>\n</ul>");
    // the blank line between them makes the list loose, as for any
    // multi-block list
    check("-\n\n  - a", "<ul>\n<li></li>\n<li>\n<p>a</p>\n</li>\n</ul>");
    // a non-empty item keeps that column for a nested list instead
    check(
        "- a\n\n  - b",
        "<ul>\n<li>\n<p>a</p>\n<ul>\n<li>b</li>\n</ul>\n</li>\n</ul>",
    );
    // and four columns past the list's own column is out of the list
    // whatever the item held
    check("-\n\n    - a", "<ul>\n<li></li>\n</ul>\n<pre><code>- a\n</code></pre>");
    check("-\n\n  x", "<ul>\n<li></li>\n</ul>\n<p>x</p>");
}

#[test]
fn tabs_after_the_code_indent_inside_a_container_stay_tabs() {
    // cmark keeps whatever whitespace follows the four columns of code indent as
    // written, so a tab there survives into the code content; the container
    // strippers rewrote it as spaces and counted tab stops from the stripped copy
    check(">     \t]", "<blockquote>\n<pre><code>\t]\n</code></pre>\n</blockquote>");
    check("-     \ty", "<ul>\n<li>\n<pre><code>\ty\n</code></pre>\n</li>\n</ul>");
    check(
        "> > \t]",
        "<blockquote>\n<blockquote>\n<pre><code>]\n</code></pre>\n</blockquote>\n</blockquote>",
    );
    check(
        "1. >\t ]",
        "<ol>\n<li>\n<blockquote>\n<pre><code>]\n</code></pre>\n</blockquote>\n</li>\n</ol>",
    );
    // a tab that ends inside the four columns is consumed, as at the top
    check("-\t  \tx", "<ul>\n<li>\n<pre><code>\tx\n</code></pre>\n</li>\n</ul>");
}

#[test]
fn an_item_ending_in_indented_code_takes_no_lazy_line() {
    // `-     code` is an item whose first block is indented code - the five
    // spaces are content, not separation - and a code block takes no lazy
    // continuation, so the unindented line under it closes the item
    check(
        "-     code\nx",
        "<ul>\n<li>\n<pre><code>code\n</code></pre>\n</li>\n</ul>\n<p>x</p>",
    );
    // an empty container line (`>` or `1. ` with nothing after the marker)
    // opens no content either, so the next unmarked line is at the root and
    // its definition resolves
    check(">\n[d]: /u\n\n[d]", "<blockquote>\n</blockquote>\n<p><a href=\"/u\">d</a></p>");
    check("1. \n[d]: /u\n\n[d]", "<ol>\n<li></li>\n</ol>\n<p><a href=\"/u\">d</a></p>");
}

#[test]
fn tab_after_a_list_marker_counts_as_columns() {
    // the separator run between a list marker and its content is measured in
    // columns, a tab advancing to the next four-column stop; using
    // list_marker's *byte* offset as the column sinks every block in the item
    check("-\ta\n\tb", "<ul>\n<li>a\nb</li>\n</ul>");
    check("-\t<!-- x -->", "<ul>\n<li>\n<!-- x -->\n</li>\n</ul>");
    check("[d]\n-\t[d]: /u", "<p><a href=\"/u\">d</a></p>\n<ul>\n<li></li>\n</ul>");
    // more than four columns of separator is content, not separation: the
    // content column is one past the marker (spec example 7)
    check("-\t\tfoo", "<ul>\n<li>\n<pre><code>  foo\n</code></pre>\n</li>\n</ul>");
    check(
        "<!-- x -->\n- \t  [d]: /u\n\t[d]<div>",
        "<!-- x -->\n<ul>\n<li>\n<pre><code>[d]: /u\n</code></pre>\n[d]<div></li>\n</ul>",
    );
    // one tab shared by two container levels (`-\t- a` with `\t\tb` under it):
    // the continuation line loses its leading spaces like any paragraph line
    check(
        "-\t- a\n\t\tb",
        "<ul>\n<li>\n<ul>\n<li>a\nb</li>\n</ul>\n</li>\n</ul>",
    );
}

#[test]
fn pathological_inputs_terminate() {
    // each of these was quadratic-to-cubic, in seconds, or overflowed the stack
    let cases = [
        ("- ".repeat(2000) + "a"),
        ("*a* ".repeat(20000)),
        ("*a".repeat(20000)),
        ("[".to_string() + &"][[".repeat(20000)),
        ("[](".repeat(20000)),
        ("<http://".repeat(20000)),
        (">".repeat(20000) + "a"),
        ("> - ".repeat(10000) + "a"),
        ("*".repeat(10000) + "a" + &"*".repeat(10000)),
        ("![".repeat(5000) + "a" + &"](i)".repeat(5000)),
        // a stack overflow is an abort, not a panic: this shape aborted the
        // process past ~50000 levels on a 2 MB thread
        ("![".repeat(150000) + "a" + &"](u)".repeat(150000)),
        // quadratic emphasis and badge floods: seconds at these sizes
        ("*a ".repeat(50000) + "b" + &" a*".repeat(50000)),
        ("_".repeat(32001) + "a" + &"*\\(_".repeat(32001)),
        ("**".repeat(36000) + "a" + &"!`***".repeat(36000)),
        ("***".repeat(29000) + "a" + &"]<a@b.c*".repeat(29000)),
        ("*[_a".repeat(26000) + &"_](u)*".repeat(26000)),
        // harmless below ~10000 tokens, quadratic above
        (")\\````".repeat(13000)),
        ("**".repeat(20001) + "a" + &"`**".repeat(20001)),
    ];
    for c in &cases {
        let t = std::time::Instant::now();
        // two of these nest to MAX_DEPTH, and a debug build's frames are
        // several times the release ones, so each conversion runs on a thread
        // with room for either
        let (c, len) = (c.clone(), c.len());
        let out = std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(move || to_html(&c))
            .expect("spawn")
            .join()
            .unwrap_or_else(|e| std::panic::resume_unwind(e));
        assert!(!out.is_empty());
        // release gets a bound tight enough that a shape losing an exponent
        // trips it (~6x the slowest case here, with room for a loaded
        // machine); debug builds are ~30x slower, so they keep a loose
        // termination bound instead
        let bound = if cfg!(debug_assertions) { 120 } else { 2 };
        assert!(
            t.elapsed().as_secs() < bound,
            "slow: {} bytes ({:?})",
            len,
            t.elapsed()
        );
    }
}

/// No input may need more stack than a plain conversion does. The payload walk
/// (inline::recycle) once took a call frame per nesting level of a link/image
/// chain, and a stack overflow is an abort that `catch_unwind` cannot recover:
/// one comment-sized payload took down every request in the process. Every
/// recursion left is bounded by MAX_DEPTH, so these chains run on a 64 KB stack.
#[test]
fn deep_inline_nesting_needs_no_stack() {
    for n in [50_000usize, 150_000, 400_000] {
        let shapes = [
            ("image chain", "![".repeat(n) + "a" + &"](u)".repeat(n)),
            ("link/image chain", "[![".repeat(n) + "a" + &"](u)".repeat(n)),
        ];
        for (label, src) in shapes {
            let out = std::thread::Builder::new()
                .stack_size(64 << 10)
                .spawn(move || to_html(&src))
                .expect("spawn")
                .join()
                .unwrap_or_else(|e| std::panic::resume_unwind(e));
            if label == "image chain" {
                assert_eq!(out, "<p><img src=\"u\" alt=\"a\" /></p>\n", "{label} n={n}");
            } else {
                // only the innermost image survives: the link it closes
                // deactivates every `[` before it, so the rest is text
                assert_eq!(out.matches("<img").count(), 1, "{label} n={n}");
                assert_eq!(out.matches("<a href").count(), 0, "{label} n={n}");
                assert!(
                    out.starts_with("<p>[![") && out.ends_with("](u)</p>\n"),
                    "{label} n={n}"
                );
            }
        }
    }
}

/// what the inline depth cap costs: past MAX_DEPTH the emphasis pass stops
/// descending into a container's children, so delimiters at the bottom of a
/// deeper chain stay literal where cmark resolves them. This is the one place
/// inline depth and cmark part company, 1000 levels deep: pinned, not fixed
#[test]
fn inline_depth_cap_keeps_deep_delimiters_literal() {
    let chain = |n: usize, inner: &str| {
        "![".repeat(n) + inner + &"](u)".repeat(n) + "\n"
    };
    // 999 levels of image around an emphasis pair still resolves it
    assert_eq!(
        to_html(&chain(999, "*a*")),
        "<p><img src=\"u\" alt=\"a\" /></p>\n"
    );
    // 1000 is one level past the cap: the pair stays literal
    assert_eq!(
        to_html(&chain(1000, "*a*")),
        "<p><img src=\"u\" alt=\"*a*\" /></p>\n"
    );
    // and a chain with nothing to resolve inside it is exact at any depth
    assert_eq!(
        to_html(&chain(100_000, "a")),
        "<p><img src=\"u\" alt=\"a\" /></p>\n"
    );
}

/// the best (shortest) of `reps` conversions of `s`, in nanoseconds: a timing
/// guard runs on a busy machine and scheduler interference only ever *adds*
/// time, so the shortest sample is the stable estimate. the reps run on a thread
/// with room for the deep-nesting shapes, spawned outside the timed region
fn best(s: &str, reps: usize) -> u128 {
    timed(s, reps).0
}

/// the same timings as `best`, plus their median: the gap between the shortest
/// sample and the median is the load signal. idle, the samples agree to a few
/// percent; under contention some get preempted and the median runs away. the
/// minimum alone cannot see load, and this signal measures only the machine
fn timed(s: &str, reps: usize) -> (u128, u128) {
    std::thread::scope(|sc| {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn_scoped(sc, move || {
                let mut v = Vec::with_capacity(reps);
                for _ in 0..reps {
                    let t0 = std::time::Instant::now();
                    let _ = to_html(s);
                    v.push(t0.elapsed().as_nanos());
                }
                v.sort_unstable();
                (v[0], v[v.len() / 2])
            })
            .expect("spawn")
            .join()
            .unwrap_or_else(|e| std::panic::resume_unwind(e))
    })
}

/// the run lengths the machine reference is timed at, in copies of a 4 MB
/// buffer: 0.5 to 16ms on the box these bounds were set on, which is the whole
/// range the shapes in the table live in
const RUNGS: [usize; 6] = [1, 2, 4, 8, 16, 32];

/// the machine reference: `passes` copies of a 4 MB buffer, each followed
/// by a checksum over the copy, timed at every rung above. no fastmd code
/// runs here, so no build of this crate can make it faster or slower: it
/// measures the machine and nothing else. returns (best, median) per rung.
///
/// prose must not be the reference: it is the thing under test, so scaling every
/// bound by its time hides a uniform slowdown, and past 2.2x turns one into a
/// skip instead of a failure. and one run length cannot see load either:
/// contention inflates a run in proportion to how long it is exposed, so a
/// single long sample can look perfectly clean while the shapes it scales are
/// all inflated equally. a ladder of doubling rungs sees it - each rung is
/// exactly twice the work of the one before, so a ratio over ~2.6 says runs of
/// that length are losing time the shorter ones are not, which is the machine
/// talking, not the shape.
fn machine(reps: usize) -> Vec<(u128, u128)> {
    let mut buf = vec![0u8; 4 << 20];
    for (i, b) in buf.iter_mut().enumerate() {
        *b = (i.wrapping_mul(7) ^ (i >> 9)) as u8;
    }
    let mut dst = vec![0u8; 4 << 20];
    let mut out = Vec::with_capacity(RUNGS.len());
    for &p in RUNGS.iter() {
        let mut v = Vec::with_capacity(reps);
        for _ in 0..reps {
            let t0 = std::time::Instant::now();
            for _ in 0..p {
                dst.copy_from_slice(&buf);
                let mut sum: u64 = 0;
                for x in dst.iter() {
                    sum = sum.wrapping_add(*x as u64);
                }
                std::hint::black_box(sum);
            }
            v.push(t0.elapsed().as_nanos());
        }
        v.sort_unstable();
        out.push((v[0], v[v.len() / 2]));
    }
    out
}

/// the largest n -> 2n ratio across the ladder: the load signal. 2.0 means
/// every rung doubled its time when it doubled its work, which is what a
/// machine with the scheduler out of the way does
fn ladder_growth(rungs: &[(u128, u128)]) -> f64 {
    rungs
        .windows(2)
        .map(|w| w[1].0 as f64 / w[0].0 as f64)
        .fold(0.0f64, f64::max)
}

#[test]
fn shapes_scale_linearly() {
    // timing guard. every size comes from the shape's own generator
    // (small.repeat(2) doubles the *text* of a nested shape, not its depth, so
    // it can time a linear thing and call that a pass), each timing is the best
    // of several runs, and n is big enough that the smaller input costs
    // milliseconds rather than timer noise. the growth cap is what a shape may
    // show when its parameter doubles: 3.0 for anything that should be linear
    // (quadratic would be 4.0), higher for the shapes that are knowingly not
    // linear, with why noted next to them. a growth cap alone cannot see a
    // constant factor, hence the absolute bound per shape, scaled by a machine
    // reference measured in the same run. those bounds are calibrated to this
    // build: a ratchet, not a memory - they catch a factor that appears from
    // here on, not one already in the baseline. on a fully loaded machine a row
    // can still trip twice in a row, so the printed reference spread and growth
    // are the tell: if several unrelated shapes move at once, re-run pinned to
    // an idle core before believing it.
    if cfg!(debug_assertions) {
        return; // debug timings are dominated by unoptimized scanning
    }
    // the machine reference (see `machine`): its best sample says how fast this
    // box is, and its spread and rung growth say whether anything measured here
    // can be trusted at all. prose is a row in the table rather than the scale,
    // so a constant factor on the most common path fails the guard instead of
    // rescaling every other bound out of sight
    // the longest rung's time on the box these bounds were set on; twice it
    // doubles every bound here, half it halves them
    const MREF: f64 = 15_700_000.0;
    // the reference's own samples: idle they agree to ~1.05, and 1.5 skips
    // the run rather than reporting failures the machine caused
    const SPREAD: f64 = 1.5;
    // each rung is exactly twice the work of the one before, so growth past
    // this is runs of that length losing time to the scheduler that the
    // shorter ones are not
    const MGROW: f64 = 2.6;
    let rungs = machine(9);
    let (m1, mmed) = rungs[rungs.len() - 1];
    let scale = m1 as f64 / MREF;
    let spread = mmed as f64 / m1 as f64;
    let mgrowth = ladder_growth(&rungs);
    if scale > 2.2 || spread > SPREAD || mgrowth > MGROW {
        println!(
            "shape scaling: SKIPPED, the machine reference took {}us at its \
             best and {}us at its median on its longest rung against a \
             {MREF:.0}us reference (scale {scale:.2}x, spread {spread:.2}x, \
             worst rung growth {mgrowth:.2}x: {}), so this machine is too \
             busy to time anything",
            m1 / 1000,
            mmed / 1000,
            rungs
                .windows(2)
                .map(|w| format!("{:.2}", w[1].0 as f64 / w[0].0 as f64))
                .collect::<Vec<_>>()
                .join(" ")
        );
        return;
    }
    // (what it is, how to make it, n to time at, allowed growth at 2n,
    //  allowed time at 2n in microseconds)
    type Case = (&'static str, fn(usize) -> String, usize, f64, u128);
    let cases: &[Case] = &[
        // the raw-HTML floods: one unclosed construct per token, so a
        // span-local terminator cache is what keeps these linear
        ("unclosed comment flood", |n| "a <!-- ".repeat(n), 20000, 3.0, 5000),
        ("unclosed PI flood", |n| "a <?".repeat(n), 25000, 3.0, 4000),
        ("unclosed CDATA flood", |n| "a <![CDATA[".repeat(n), 12500, 3.0, 7000),
        ("unclosed declaration flood", |n| "a <!X ".repeat(n), 25000, 3.0, 4000),
        // inline floods that must stay linear
        ("emphasis pairs", |n| "*a* ".repeat(n), 25000, 3.0, 11000),
        ("emphasis openers", |n| "*a".repeat(n), 25000, 3.0, 7000),
        ("link tail flood", |n| "[](".repeat(n), 25000, 3.0, 6000),
        ("autolink flood", |n| "<http://".repeat(n), 25000, 3.0, 4000),
        ("bracket flood", |n| "[".to_string() + &"][[".repeat(n), 12500, 3.0, 60000),
        // emphasis runs broken by an escape: each `***` pairs with the run after
        // it, so the closer search hops through the earlier pairs and must stop
        // at the class floor on every hop, or the walk is O(n) per closer
        ("escaped-star emphasis flood", |n| "***\\".repeat(n), 20000, 3.0, 8000),
        ("star-bracket emphasis flood", |n| "***]***".repeat(n), 10000, 3.0, 6000),
        // `<` openers with a `>` far behind: each is an autolink candidate that
        // must die at the next `<`, not after a full scan of the rest of the span
        ("autolink candidate flood", |n| {
            "__<?".repeat(n) + "a" + &"]]>".repeat(n)
        }, 20000, 3.0, 16000),
        // the link-tail family: a destination whose parens never balance must
        // stop scanning (cmark bounds the depth at 32), and a resolved link must
        // not re-walk the whole opener stack to deactivate earlier ones
        ("unbalanced link tail flood", |n| "(](u)[x]".repeat(n), 10000, 3.0, 19000),
        ("dead opener link flood", |n| "[]()[".repeat(n), 10000, 3.0, 4000),
        // container chains: past MAX_DEPTH the markers become text, so growth is
        // linear in size again, but each level still re-copies the rest of the
        // buffer through the scratch, and that allocator-bound work measures
        // 2.1-3.0x. the cap stays under the quadratic 4.0, since a cap sitting at
        // 4.0 is exactly the number it is meant to catch
        ("deep list chain", |n| "- ".repeat(n) + "a", 6000, 3.5, 40000),
        ("deep blockquote chain", |n| "> ".repeat(n) + "a", 200000, 3.8, 85000),
        // this one measures 2.8-3.8x in a full-suite run (2.0x on its own): it is
        // the allocator-bound row at its noisiest, so its cap sits just under 4.0
        ("deep quote-list chain", |n| "> - ".repeat(n) + "a", 200000, 3.9, 150000),
        ("ordered chain (one line)", |n| "1. ".repeat(n), 3000000, 3.8, 225000),
        // a chain of nested emphasis pairs, and the `_`/`*\(` shape whose cost
        // switches on at particular n: both are O(n) per level if the captured
        // range is re-walked for every matched pair
        ("nested emphasis chain", |n| {
            "*a ".repeat(n) + "b" + &" a*".repeat(n)
        }, 25000, 3.0, 10000),
        ("underscore paren flood", |n| {
            "_".repeat(n) + "a" + &"*\\(_".repeat(n)
        }, 32001, 3.0, 14000),
        // a chain of nested images: in the table so its cost cannot creep back
        // up, and in `deep_inline_nesting_needs_no_stack` so its stack cannot
        ("deep image chain", |n| {
            "![".repeat(n) + "a" + &"](u)".repeat(n)
        }, 25000, 3.0, 12000),
        // an escaped backtick leaves an unmatched run of 2 behind, so every later
        // run is 3 long and each code span search used to walk to the end of the
        // text for a closer that never comes; a failed length is now remembered
        ("escaped backtick flood", |n| ")\\````".repeat(n), 20000, 3.0, 12000),
        // plain prose, the most common path in the world: a row rather than the
        // scale, so a constant factor here fails the guard instead of moving it
        ("prose", |n| "the quick brown fox jumps over the lazy dog ".repeat(n), 100000, 3.0, 5000),
        // the two shapes that are still superlinear, pinned so a fix shows up here and a worse shape
        // cannot silently return. an item is gathered into a buffer and parsed from there, so a line
        // of content is looked at once per level of nesting it sits in: size times depth, and doubling
        // the depth doubles the size too. the cost per look is small now (whitespace is skipped a
        // block at a time, and an item that is one line of the source is parsed from the source
        // without a copy, which took a chain of nested markers from a copy per level to none), so the
        // indented shape measures 4.5-4.6x and the marker shape 8.0-8.2x for twice the depth
        ("indented nested list", |n| {
            (0..n).map(|i| " ".repeat(2 * i) + "- a\n").collect()
        }, 400, 6.0, 30000),
        // same, with a marker per column instead of per level
        ("marker nested list", |n| format!("{}a", "  - ".repeat(n)).repeat(n), 900, 9.5, 90000),
        // the shapes the destination depth bound and the deactivation watermark
        // made linear: they stay under the linear cap so the fix cannot walk back
        ("def-line bracket flood", |n| {
            "  [x]: /u\n[".repeat(n)
        }, 4000, 3.0, 3500),
        ("cdata tail flood", |n| "](u)<?<![CDATA[".repeat(n), 4000, 3.0, 5000),
        // a chain of nested images whose alt was once rendered by recursing per
        // level: linear now, so it sits under the linear cap at a bigger n
        ("image tail flood", |n| {
            "![ \n".repeat(n) + "a" + &"](u)".repeat(n)
        }, 20000, 3.0, 12000),
        // the rest of the link-tail family, all linear now
        ("def-line bracket flood bare", |n| "[x]: /u\n[".repeat(n), 10000, 3.0, 8000),
        ("def-line paren flood", |n| {
            "[x]: /u\n([".repeat(n) + "a" + &"-->[x]".repeat(n)
        }, 8000, 3.0, 14000),
        ("def-line image flood", |n| "[x]: /u\n__![".repeat(n), 10000, 3.0, 10000),
        ("comment tail link flood", |n| {
            "([x]".repeat(n) + "a" + &"<!-- c -->\n](u)<".repeat(n)
        }, 10000, 3.0, 15000),
        ("autolink bracket flood", |n| "<http://](u)[[".repeat(n), 10000, 3.0, 8000),
        // emphasis runs either side of a marker, quadratic for the same reason
        // the badge flood was: two are linear now, the third is knowingly not
        ("star backtick tail flood", |n| {
            "**".repeat(n) + "a" + &"!`***".repeat(n)
        }, 20000, 3.0, 6000),
        ("autolink star flood", |n| {
            "***".repeat(n) + "a" + &"]<a@b.c*".repeat(n)
        }, 20000, 3.0, 10000),
        // the badge flood (`*[_a` + `_](u)*` repeated) was quadratic and pinned
        // at 5.5x, since a growth cap on a known-quadratic shape cannot see a
        // constant factor. it is linear now, so it moves under the linear cap at
        // 20x the size, where a factor has nowhere to hide either
        ("badge emphasis flood", |n| {
            "*[_a".repeat(n) + &"_](u)*".repeat(n)
        }, 20000, 3.0, 20000),
        // one closing run over many openers: each match resumed its search at the closer and walked
        // past every opener already taken, quadratic, pinned at 5.5x until it resumed where it left off
        ("long closing run flood", |n| {
            "__1. <http://".repeat(n) + "a" + &"__".repeat(n)
        }, 60000, 3.0, 50000),
        // one long definition used over and over: the output was quadratic too, until it got a budget
        ("reference expansion", |n| {
            format!("[a]: /{}\n\n", "u".repeat(4 * n)) + &"[a]".repeat(n)
        }, 20000, 3.0, 12000),
        // the emit walk for each link looked for its emphasis from the first match of the paragraph
        ("links with emphasis", |n| "[*b*](u) ".repeat(n), 10000, 3.0, 8000),
        // every match of the closing run skipped all the links again to get to the next opener
        ("closing run over links", |n| "*a[](u)".repeat(n) + &"*".repeat(n), 10000, 3.0, 14000),
        // runs of a new length each time, so no failed search told the next one anything
        ("distinct backtick runs", |n| {
            (64..).map(|k| "`".repeat(k) + " ").scan(0, |t, s| { *t += s.len(); (*t < n).then_some(s) }).collect()
        }, 400000, 3.0, 9000),
    ];
    // every shape is measured even when one fails, and the whole table
    // prints with `cargo test --release -- --nocapture`, so a cap that
    // is too tight (or a fix that made room to tighten one) is visible
    let mut rows = Vec::with_capacity(cases.len());
    let mut fails = Vec::new();
    // the growth of the rows that must be linear, printed as the reader's own
    // tell: a single regressed shape cannot move a median of twenty-odd, while a
    // busy machine inflates all of them at once. the guard does not *decide* on
    // it (the machine reference does), because on a build where most of these
    // shapes are quadratic the median sits at 4x and a median-based skip would
    // skip the most regressed build of all
    let mut linear = Vec::new();
    // what a row failed on, so a second timing can confirm it
    let mut tripped: Vec<usize> = Vec::new();
    // one pass over the table: measure, then say what (if anything) the
    // row failed on. the verdict is a string rather than a push into
    // `fails` so a row can be re-timed below before it counts
    let mut verdict: Vec<Option<String>> = Vec::with_capacity(cases.len());
    for (what, gen, n, cap, abs_us) in cases {
        let (a, b) = (gen(*n), gen(n * 2));
        // the same number of reps at both sizes: with 5 at n and 3 at 2n the 2n
        // minimum is the noisier of the two, and that asymmetry alone pushed
        // linear shapes to 3-4x on a loaded machine. equal reps makes the ratios
        // mean the same thing idle and loaded, so no shape-dependent skip is needed
        let (t1, t2) = (best(&a, 5), best(&b, 5));
        let ratio = t2 as f64 / t1 as f64;
        if *cap <= 3.0 {
            linear.push(ratio);
        }
        let budget = *abs_us as f64 * 1000.0 * scale;
        rows.push(format!(
            "  {what}: {}us -> {}us = {:.2}x (cap {cap:.1}, abs {}us)",
            t1 / 1000,
            t2 / 1000,
            ratio,
            (budget / 1000.0) as u128
        ));
        if t1 <= 150_000 {
            // not a load question, and a re-timing cannot fix it: the row is
            // mis-sized, so it counts at once rather than going through the retry
            fails.push(format!("{what}: n={n} is too small to time ({t1}ns)"));
            verdict.push(None);
            continue;
        }
        let bad = if ratio > *cap {
            Some(format!(
                "{what}: {}us -> {}us is {:.1}x growth for a 2x input, over the {:.1}x cap",
                t1 / 1000,
                t2 / 1000,
                ratio,
                cap
            ))
        } else if t2 as f64 > budget {
            Some(format!(
                "{what}: {}us at 2n is over the {}us absolute bound: the \
                 shape still grows {:.2}x, so this is a constant-factor \
                 regression, not a complexity one",
                t2 / 1000,
                (budget / 1000.0) as u128,
                ratio
            ))
        } else {
            None
        };
        if bad.is_some() {
            tripped.push(verdict.len());
        }
        verdict.push(bad);
    }
    // a row that trips is timed again before it counts: on a shared machine one
    // unlucky sample can push a single row over its cap while the rest of the
    // table stays clean, and a real regression trips twice. the retry uses more
    // reps, so it is the more optimistic of the two readings
    for k in tripped {
        let (what, gen, n, cap, abs_us) = cases[k];
        let (a, b) = (gen(n), gen(n * 2));
        let (t1, t2) = (best(&a, 7), best(&b, 7));
        let ratio = t2 as f64 / t1 as f64;
        let budget = abs_us as f64 * 1000.0 * scale;
        let again = if ratio > cap || t2 as f64 > budget {
            format!(
                "{what}: {}us -> {}us = {:.2}x on a second timing (cap \
                 {cap:.1}, abs bound {}us)",
                t1 / 1000,
                t2 / 1000,
                ratio,
                (budget / 1000.0) as u128
            )
        } else {
            String::new()
        };
        if !again.is_empty() {
            let first = verdict[k].take().unwrap();
            fails.push(format!("{first}\n  confirmed: {again}"));
        } else {
            rows[k] = format!("{}  [tripped once, clean on a re-timing]", rows[k]);
        }
    }
    // the reference again now the table is measured: contention that starts
    // partway through still shows as samples spreading out, or as the longer run
    // losing more time to the scheduler than the shorter one
    let rungs2 = machine(9);
    let (d1, dmed) = rungs2[rungs2.len() - 1];
    let spread2 = dmed as f64 / d1 as f64;
    let mgrowth2 = ladder_growth(&rungs2);
    linear.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let median = linear[linear.len() / 2];
    println!(
        "shape scaling (machine reference {}us best / {}us median on its \
         longest rung against a {MREF:.0}us reference, scale {scale:.2}x, \
         spread {spread:.2}x, worst rung growth {mgrowth:.2}x; median \
         growth of the {} linear rows {median:.2}x):\n{}",
        m1 / 1000,
        mmed / 1000,
        linear.len(),
        rows.join("\n")
    );
    if spread2 > SPREAD || mgrowth2 > MGROW {
        println!(
            "reference after the table: {}us best, {}us median (spread \
             {spread2:.2}x, worst rung growth {mgrowth2:.2}x: {}), too \
             busy to time anything, ignoring the rows above",
            d1 / 1000,
            dmed / 1000,
            rungs2
                .windows(2)
                .map(|w| format!("{:.2}", w[1].0 as f64 / w[0].0 as f64))
                .collect::<Vec<_>>()
                .join(" ")
        );
        return;
    }
    // the median growth is printed, not acted on (see the note on `linear`).
    // what the guard does about load is read the machine reference twice, before
    // the table and after it, and re-time any row that trips: under *sustained*
    // load a busy machine and a slower shape still look alike for a single row,
    // so the guard shows its working and the reader decides
    assert!(
        fails.is_empty(),
        "{} failures:\n{}\n(machine reference {}us against a {MREF:.0}us \
         reference, scale {scale:.2}x, spread {spread:.2}x, growth \
         {mgrowth:.2}x, median linear growth {median:.2}x - if the machine \
         was busy, re-run pinned to an idle core)",
        fails.len(),
        fails.join("\n"),
        m1 / 1000,
    );
}

/// the extension shapes: they have options of their own, so they are timed here. each was 200 times
/// slower than now or worse, so a wide margin tells it from a busy machine
#[test]
fn extension_shapes_are_not_quadratic() {
    if cfg!(debug_assertions) {
        return; // timing a debug build measures nothing useful
    }
    let gfm = crate::Options { tables: true, tasklists: true, footnotes: true, autolinks: true, single_tilde: true, ..Default::default() };
    let shapes: [(&str, String); 3] = [
        ("scheme flood", "://".repeat(340_000)),
        ("tilde mismatch flood", "~a ".repeat(32_000) + &"b~~ ".repeat(32_000)),
        ("tildes in links", "~a [~x~](u) ".repeat(40_000) + &"b~~ ".repeat(40_000)),
    ];
    for (what, s) in shapes {
        let took = (0..3)
            .map(|_| {
                let t = std::time::Instant::now();
                assert!(!crate::to_html_opt(&s, &gfm).is_empty());
                t.elapsed().as_millis()
            })
            .min()
            .unwrap();
        assert!(took < 150, "{what}: {took}ms");
    }
}

#[test]
fn references_expand_up_to_cmarks_limit() {
    // 1000 bytes of destination each: 100 of them fit, and the rest stay text
    let def = format!("[a]: /{}\n\n", "u".repeat(999));
    let out = to_html(&(def.clone() + &"[a]".repeat(300)));
    assert_eq!(out.matches("<a href").count(), 100);
    assert!(out.ends_with("[a][a]</p>\n"));
    // the title counts like the destination
    let out = to_html(&(format!("[a]: /u \"{}\"\n\n", "t".repeat(998)) + &"![a]".repeat(300)));
    assert_eq!(out.matches("<img").count(), 100);
    // a longer input allows more
    let s = def + &"[a]".repeat(400) + &" ".repeat(150_000) + "x";
    assert_eq!(to_html(&s).matches("<a href").count(), s.len() / 1000);
}

#[test]
fn code_spans_open_with_up_to_1000_backticks() {
    for (k, code) in [(64, true), (80, true), (1000, true), (1001, false)] {
        let t = "`".repeat(k);
        assert_eq!(to_html(&format!("{t}a{t}")).contains("<code>a</code>"), code, "{k}");
        // after an opener that found nothing, which is when the run table takes over
        assert_eq!(to_html(&format!("``` {t}a{t} {t} b")).contains("<code>a</code>"), code, "{k} after a failure");
    }
    assert_eq!(to_html("``a `b` `` c ``` d `` e `"), "<p><code>a `b` </code> c ``` d `` e `</p>\n");
}

#[test]
fn colliding_labels_stay_fast() {
    // the hash is keyed per map: the same labels go to different places every time
    let keys = |m: &crate::refs::Map| {
        use std::hash::BuildHasher;
        m.hasher().hash_one(b"label".to_vec())
    };
    assert_ne!(keys(&Default::default()), keys(&Default::default()));
}

#[test]
fn raw_html_token_fuzz_never_panic() {
    // the panic needed a closed construct, then a stray terminator, then an
    // unclosed opener of the same kind, all in one span: 31 bytes of
    // single-character noise never builds that, so this generator works in
    // construct-sized tokens
    let alpha: [&str; 14] = [
        "<!--", "-->", "<![CDATA[", "]]>", "<?", "?>", "<!X ", "<b>",
        "</b>", "a ", "\n", "![*a](u)*", "*__", "<!---->",
    ];
    let mut st: u64 = 0x9E3779B97F4A7C15;
    for _ in 0..4000 {
        st = st
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let n = 1 + (st >> 60) as usize; // 1..16 tokens
        let mut s = String::new();
        let mut r = st;
        for _ in 0..n {
            r = r
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            s.push_str(alpha[(r >> 33) as usize % alpha.len()]);
        }
        let _ = to_html(&s);
    }
}

#[test]
fn random_bytes_never_panic() {
    // deterministic fuzz over a markdown-heavy alphabet; `?` is in it so the
    // corpus builds `<!--`, `<?` and `<![CDATA[` whose terminators may land on a
    // later line, which a line-local scan gets wrong
    let alpha = b"*_~[]()<>`\\#!?\"'&;: \n\t-abz.\x01\x00/\xFF";
    let mut st: u64 = 0x243F6A8885A308D3;
    for _ in 0..20000 {
        st = st.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let n = (st >> 59) as usize; // 0..31 bytes
        let mut s = String::new();
        let mut r = st;
        for _ in 0..n {
            r = r.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            s.push(alpha[(r >> 33) as usize % alpha.len()] as char);
        }
        let _ = to_html(&s);
    }
}

#[test]
fn a_run_length_with_no_closer_is_remembered_without_hiding_other_lengths() {
    // the unmatched ``` and `` stay literal, while spans of other lengths
    // before and after them still match
    check("``a` ``b `c` ```d `` e`", "<p><code>a` </code>b <code>c</code> ```d `` e`</p>");
    check("`` ` `` `x` ``", "<p><code>`</code> <code>x</code> ``</p>");
}

#[test]
fn an_empty_item_holds_nothing_that_is_indented_short_of_its_content_column() {
    // ` 11.` has no content, so its content column is 5: a tab (column 4) is
    // short of it, cannot nest a list, and at 4 columns is indented code
    check(" 11.\n\t1.", "<ol start=\"11\">\n<li></li>\n</ol>\n<pre><code>1.\n</code></pre>");
    // the same line indented past the column nests as usual
    check("-\n  - a", "<ul>\n<li>\n<ul>\n<li>a</li>\n</ul>\n</li>\n</ul>");
}

#[test]
fn a_definition_that_is_the_whole_content_of_an_item_renders_nothing_even_with_a_tab() {
    // the tab dedents to one leftover space, so the definition is indented
    check("1.\n\t[x]:*", "<ol>\n<li></li>\n</ol>");
    check("1.\n\t[x]:*\n\n[x]", "<ol>\n<li></li>\n</ol>\n<p><a href=\"*\">x</a></p>");
    // four columns of leftover indent is code, not a definition
    check("-\n      [x]: /u", "<ul>\n<li>\n<pre><code>[x]: /u\n</code></pre>\n</li>\n</ul>");
}

#[test]
fn a_lazy_line_after_an_open_fence_or_html_block_ends_the_container() {
    // a lazy continuation needs an open paragraph: after the contents of a
    // fence or an html block the unmarked line leaves the quote or item, and
    // used to land in the code with the internal marker byte still on it
    // (invalid UTF-8 in release, a debug_assert in debug; present since 0.1.0)
    check(">```\n>x\nt", "<blockquote>\n<pre><code>x\n</code></pre>\n</blockquote>\n<p>t</p>");
    check("- ```\n  x\nt", "<ul>\n<li>\n<pre><code>x\n</code></pre>\n</li>\n</ul>\n<p>t</p>");
    check("> <div>\n> x\nt", "<blockquote>\n<div>\nx\n</blockquote>\n<p>t</p>");
    check("- <div>\n  x\nt", "<ul>\n<li>\n<div>\nx\n</li>\n</ul>\n<p>t</p>");
    check("> <!-- x\n> y -->\nt", "<blockquote>\n<!-- x\ny -->\n</blockquote>\n<p>t</p>");
    // behind nested containers: the innermost one that loses the line ends it
    check(
        "> - ```\n>   x\nt",
        "<blockquote>\n<ul>\n<li>\n<pre><code>x\n</code></pre>\n</li>\n</ul>\n</blockquote>\n<p>t</p>",
    );
    check(
        "- - ```\n    x\n  t",
        "<ul>\n<li>\n<ul>\n<li>\n<pre><code>x\n</code></pre>\n</li>\n</ul>\nt</li>\n</ul>",
    );
    // a fence the inner quote loses to a missing `>` is over: the line is a
    // paragraph of the outer quote, and a lazy line may follow it
    check(
        "> > ```\n> x\nt",
        "<blockquote>\n<blockquote>\n<pre><code></code></pre>\n</blockquote>\n<p>x\nt</p>\n</blockquote>",
    );
    // an html block of type 7 started in a list item ends with the item
    check(
        "> - # h\n>   </script>\n> q\n       code\n> t",
        "<blockquote>\n<ul>\n<li>\n<h1>h</h1>\n</script>\n</li>\n</ul>\n<p>q\ncode\nt</p>\n</blockquote>",
    );
}

#[test]
fn the_lazy_marker_never_reaches_the_output() {
    for md in [">```\n>`\nt", "- ```\n  `\nt", ">~~~\n>x\ny", "> <div>\n> x\nt", "> > > > ```\n> > > > x\nt"] {
        assert!(!to_html(md).as_bytes().contains(&0xFF), "{md:?}");
    }
}

#[test]
fn an_item_opening_with_a_type7_html_line_gets_a_newline_after_li() {
    check("- <span>", "<ul>\n<li>\n<span>\n</li>\n</ul>");
    check("1. <a>\n   x", "<ol>\n<li>\n<a>\nx\n</li>\n</ol>");
    check("- a\n  <span>", "<ul>\n<li>a\n<span></li>\n</ul>");
}

#[test]
fn an_indented_line_continues_an_open_paragraph_for_lazy_text() {
    check("> a\n>     b\nc", "<blockquote>\n<p>a\nb\nc</p>\n</blockquote>");
    check("- a\n      b\nc", "<ul>\n<li>a\nb\nc</li>\n</ul>");
    check("> a\n\n>     b\nc", "<blockquote>\n<p>a</p>\n</blockquote>\n<blockquote>\n<pre><code>b\n</code></pre>\n</blockquote>\n<p>c</p>");
}

#[test]
fn items_and_quotes_that_are_one_line_parse_from_the_source_like_the_buffered_ones() {
    // an item or a quote that is one line of the source is parsed from the source without a copy:
    // every expected string is cmark 0.31.2 output (`--unsafe`)
    let cases: &[(&str, &str)] = &[
        ("- - - a\n", "<ul>\n<li>\n<ul>\n<li>\n<ul>\n<li>a</li>\n</ul>\n</li>\n</ul>\n</li>\n</ul>\n"),
        ("- - - a", "<ul>\n<li>\n<ul>\n<li>\n<ul>\n<li>a</li>\n</ul>\n</li>\n</ul>\n</li>\n</ul>\n"),
        ("> > > a\n", "<blockquote>\n<blockquote>\n<blockquote>\n<p>a</p>\n</blockquote>\n</blockquote>\n</blockquote>\n"),
        ("> > > a", "<blockquote>\n<blockquote>\n<blockquote>\n<p>a</p>\n</blockquote>\n</blockquote>\n</blockquote>\n"),
        ("1. 1. 1. a\n", "<ol>\n<li>\n<ol>\n<li>\n<ol>\n<li>a</li>\n</ol>\n</li>\n</ol>\n</li>\n</ol>\n"),
        ("1. 1. 1. a", "<ol>\n<li>\n<ol>\n<li>\n<ol>\n<li>a</li>\n</ol>\n</li>\n</ol>\n</li>\n</ol>\n"),
        ("-\ta\n", "<ul>\n<li>a</li>\n</ul>\n"),
        ("- \ta\n", "<ul>\n<li>a</li>\n</ul>\n"),
        (">\ta\n", "<blockquote>\n<p>a</p>\n</blockquote>\n"),
        ("> \ta\n", "<blockquote>\n<p>a</p>\n</blockquote>\n"),
        (">\t>\ta\n", "<blockquote>\n<blockquote>\n<p>a</p>\n</blockquote>\n</blockquote>\n"),
        ("- > - > a\n", "<ul>\n<li>\n<blockquote>\n<ul>\n<li>\n<blockquote>\n<p>a</p>\n</blockquote>\n</li>\n</ul>\n</blockquote>\n</li>\n</ul>\n"),
        ("> - > - a\n", "<blockquote>\n<ul>\n<li>\n<blockquote>\n<ul>\n<li>a</li>\n</ul>\n</blockquote>\n</li>\n</ul>\n</blockquote>\n"),
        ("- a\n  - b\n    - c\n", "<ul>\n<li>a\n<ul>\n<li>b\n<ul>\n<li>c</li>\n</ul>\n</li>\n</ul>\n</li>\n</ul>\n"),
        ("-   - -   a\n", "<ul>\n<li>\n<ul>\n<li>\n<ul>\n<li>a</li>\n</ul>\n</li>\n</ul>\n</li>\n</ul>\n"),
        ("- - - \n", "<hr />\n"),
        ("- - -\n", "<hr />\n"),
        ("> > >\n", "<blockquote>\n<blockquote>\n<blockquote>\n</blockquote>\n</blockquote>\n</blockquote>\n"),
        ("   - - a\n", "<ul>\n<li>\n<ul>\n<li>a</li>\n</ul>\n</li>\n</ul>\n"),
        ("- - a\n\n- - b\n", "<ul>\n<li>\n<ul>\n<li>a</li>\n</ul>\n</li>\n<li>\n<ul>\n<li>b</li>\n</ul>\n</li>\n</ul>\n"),
        ("- - a\n  b\n", "<ul>\n<li>\n<ul>\n<li>a\nb</li>\n</ul>\n</li>\n</ul>\n"),
        ("> > a\nb\n", "<blockquote>\n<blockquote>\n<p>a\nb</p>\n</blockquote>\n</blockquote>\n"),
        ("- > a\nb\n", "<ul>\n<li>\n<blockquote>\n<p>a\nb</p>\n</blockquote>\n</li>\n</ul>\n"),
        ("1.\ta\n", "<ol>\n<li>a</li>\n</ol>\n"),
        ("- a\n- b\n- c\n", "<ul>\n<li>a</li>\n<li>b</li>\n<li>c</li>\n</ul>\n"),
        ("> a\n> b\n", "<blockquote>\n<p>a\nb</p>\n</blockquote>\n"),
        ("> a\n\n> b\n", "<blockquote>\n<p>a</p>\n</blockquote>\n<blockquote>\n<p>b</p>\n</blockquote>\n"),
        ("- a\n\n  b\n", "<ul>\n<li>\n<p>a</p>\n<p>b</p>\n</li>\n</ul>\n"),
        ("-  a\n", "<ul>\n<li>a</li>\n</ul>\n"),
        ("-     a\n", "<ul>\n<li>\n<pre><code>a\n</code></pre>\n</li>\n</ul>\n"),
        ("- - - a\n  - b\n", "<ul>\n<li>\n<ul>\n<li>\n<ul>\n<li>a</li>\n</ul>\n</li>\n<li>b</li>\n</ul>\n</li>\n</ul>\n"),
        ("> > a\n> b\n", "<blockquote>\n<blockquote>\n<p>a\nb</p>\n</blockquote>\n</blockquote>\n"),
        ("- - - a b *c* `d`\n", "<ul>\n<li>\n<ul>\n<li>\n<ul>\n<li>a b <em>c</em> <code>d</code></li>\n</ul>\n</li>\n</ul>\n</li>\n</ul>\n"),
        (">    a\n", "<blockquote>\n<p>a</p>\n</blockquote>\n"),
        ("- [x]: /u\n", "<ul>\n<li></li>\n</ul>\n"),
        ("- # h\n", "<ul>\n<li>\n<h1>h</h1>\n</li>\n</ul>\n"),
        ("- ```\n  code\n  ```\n", "<ul>\n<li>\n<pre><code>code\n</code></pre>\n</li>\n</ul>\n"),
        ("> > ```\n> > x\n> > ```\n", "<blockquote>\n<blockquote>\n<pre><code>x\n</code></pre>\n</blockquote>\n</blockquote>\n"),
        ("- - - a\r\n", "<ul>\n<li>\n<ul>\n<li>\n<ul>\n<li>a</li>\n</ul>\n</li>\n</ul>\n</li>\n</ul>\n"),
        ("1) - > a\n", "<ol>\n<li>\n<ul>\n<li>\n<blockquote>\n<p>a</p>\n</blockquote>\n</li>\n</ul>\n</li>\n</ol>\n"),
        ("+ + + a\n", "<ul>\n<li>\n<ul>\n<li>\n<ul>\n<li>a</li>\n</ul>\n</li>\n</ul>\n</li>\n</ul>\n"),
        ("* * a\n", "<ul>\n<li>\n<ul>\n<li>a</li>\n</ul>\n</li>\n</ul>\n"),
        ("- - ***\n", "<ul>\n<li>\n<ul>\n<li>\n<hr />\n</li>\n</ul>\n</li>\n</ul>\n"),
        ("- * * *\n", "<ul>\n<li>\n<hr />\n</li>\n</ul>\n"),
        ("> -\n", "<blockquote>\n<ul>\n<li></li>\n</ul>\n</blockquote>\n"),
        ("- >\n", "<ul>\n<li>\n<blockquote>\n</blockquote>\n</li>\n</ul>\n"),
        ("- >\n  b\n", "<ul>\n<li>\n<blockquote>\n</blockquote>\nb</li>\n</ul>\n"),
    ];
    for (src, want) in cases {
        assert_eq!(&to_html(src), want, "input {src:?}");
    }
}

#[test]
fn a_closer_resumes_its_search_at_its_last_opener_without_crossing_a_pair() {
    // the first two are what resuming past the opener got wrong. expected strings are cmark 0.31.2 output
    let cases: &[(&str, &str)] = &[
        ("**)***>*a.**(**\n", "<p><strong>)</strong><em>&gt;*a.</em><em>(</em>*</p>\n"),
        ("**]***`\n*!**>**\n", "<p><strong>]</strong><em>`\n*!</em><em>&gt;</em>*</p>\n"),
        ("*a **b* c**\n", "<p><em>a <em><em>b</em> c</em></em></p>\n"),
        ("***a** b*\n", "<p><em><strong>a</strong> b</em></p>\n"),
        ("____a____\n", "<p><strong><strong>a</strong></strong></p>\n"),
        ("__a __b__ c__\n", "<p><strong>a <strong>b</strong> c</strong></p>\n"),
        ("*_*_a_*_*\n", "<p><em>_</em><em>a</em><em>_</em></p>\n"),
        ("**a*b*c**d**\n", "<p><strong>a<em>b</em>c</strong>d**</p>\n"),
        ("*a*a*a*a*\n", "<p><em>a</em>a<em>a</em>a*</p>\n"),
        ("__1. <http://__1. <http://a____\n", "<p><strong>1. &lt;http://<strong>1. &lt;http://a</strong></strong></p>\n"),
        ("__x__y__z__ ____\n", "<p><strong>x__y__z</strong> ____</p>\n"),
        ("***a***b***c***\n", "<p><em><strong>a</strong></em>b<em><strong>c</strong></em></p>\n"),
        ("*a **b *c* d** e*\n", "<p><em>a <strong>b <em>c</em> d</strong> e</em></p>\n"),
        ("_a_b_c_ __d__e__\n", "<p><em>a_b_c</em> <strong>d__e</strong></p>\n"),
        ("* *a* * *b* *\n", "<ul>\n<li><em>a</em> * <em>b</em> *</li>\n</ul>\n"),
        ("**a**b**c**d**\n", "<p><strong>a</strong>b<strong>c</strong>d**</p>\n"),
        ("*****a*****\n", "<p><em><strong><strong>a</strong></strong></em></p>\n"),
        ("a***b***c ***d*** ***\n", "<p>a<em><strong>b</strong></em>c <em><strong>d</strong></em> ***</p>\n"),
    ];
    for (src, want) in cases {
        assert_eq!(&to_html(src), want, "input {src:?}");
    }
}

#[test]
fn lazy_line_after_half_consumed_tab_keeps_utf8() {
    // the prefix walk stops inside a tab; the lazy line must not start inside the next character
    let out = to_html("+ 1. a\n \t\u{e9}\n");
    assert_eq!(out, "<ul>\n<li>\n<ol>\n<li>a\n\u{e9}</li>\n</ol>\n</li>\n</ul>\n");
}

#[test]
fn no_space_between_definition_label_and_colon() {
    check("[x] :/u\n\n[x]\n", "<p>[x] :/u</p>\n<p>[x]</p>\n");
    check("- [x] foo\nbar\n", "<ul>\n<li>[x] foo\nbar</li>\n</ul>\n");
}

#[test]
fn fence_info_word_is_taken_after_decoding() {
    // cmark decodes character references and escapes first, then cuts at the first whitespace
    check("```a&#32;b\nx\n```\n", "<pre><code class=\"language-a\">x\n</code></pre>\n");
    check("``` &#32;a b\nx\n```\n", "<pre><code class=\"language-a\">x\n</code></pre>\n");
    check("```a&amp;b c\nx\n```\n", "<pre><code class=\"language-a&amp;b\">x\n</code></pre>\n");
    check("```\u{b}js\nx\n```\n", "<pre><code class=\"language-js\">x\n</code></pre>\n");
}

#[test]
fn normalize_matches_a_byte_at_a_time() {
    // every string of up to 7 of these, on its own and past a run longer than a vector
    let parts: [&str; 5] = ["\r", "\n", "\0", "a", "\u{e9}"];
    for len in 0..=7u32 {
        for mut k in 0..5usize.pow(len) {
            let mut s = String::new();
            for _ in 0..len {
                s += parts[k % 5];
                k /= 5;
            }
            for s in [s.clone(), "x".repeat(17) + &s] {
                let want = s.replace("\r\n", "\n").replace('\r', "\n").replace('\0', "\u{fffd}");
                assert_eq!(crate::normalize(s.as_bytes()), want.as_bytes(), "{s:?}");
            }
        }
    }
}

#[test]
fn html_blocks_end_where_a_plain_search_says() {
    // the end at every offset around the vector sizes, after near misses, or not there at all
    let shapes = [("<!--", "-->", "->-- >"), ("<?", "?>", ">? >"), ("<!X", ">", "-?]"), ("<![CDATA[", "]]>", "]>]] >"), ("<pre>", "</PRE>", "</pr><pre>< /pre>")];
    for (open, close, near) in shapes {
        for pad in 0..70 {
            let fill = "x".repeat(pad);
            // closed, the next line is a paragraph; open, it belongs to the block
            let line = format!("{open} {near}{fill}{close}y");
            assert_eq!(to_html(&format!("{line}\n*a*")), format!("{line}\n<p><em>a</em></p>\n"), "{line}");
            let line = format!("{open} {near}{fill}");
            assert_eq!(to_html(&format!("{line}\n*a*")), format!("{line}\n*a*\n"), "{line}");
        }
    }
}

// cmark's limit is on the bytes between the brackets: 1000 is a label, 1001 is not
#[test]
fn a_reference_label_may_have_1000_bytes() {
    for n in [998, 999, 1000] {
        let l = "a".repeat(n);
        assert_eq!(to_html(&format!("[{l}]: /u\n\n[y][{l}]\n")), "<p><a href=\"/u\">y</a></p>\n", "{n}");
    }
    let l = "a".repeat(1001);
    assert_eq!(to_html(&format!("[{l}]: /u\n\n[y][{l}]\n")), format!("<p>[{l}]: /u</p>\n<p>[y][{l}]</p>\n"));
}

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
    // a control byte is neither whitespace nor punctuation: cmark's ASCII
    // ispunct is exactly the four printable ranges, and a `_` run may only
    // close when what follows is whitespace or one of them. `_>_\x01`
    // stayed emphasized while c_punct counted every non-alphanumeric
    // non-space char as punctuation
    check("_>_\u{1}", "<p>_&gt;_\u{1}</p>");
    check("_a_\u{1}", "<p>_a_\u{1}</p>");
    // `*` carries no such extra condition, and a real punctuation byte
    // still closes an underscore run
    check("*a*\u{1}", "<p><em>a</em>\u{1}</p>");
    check("_a_!", "<p><em>a</em>!</p>");
}

#[test]
fn links() {
    check("[text](url)", "<p><a href=\"url\">text</a></p>");
    check("![alt](img.png)", "<p><img src=\"img.png\" alt=\"alt\" /></p>");
    check("[t](u \"title\")", "<p><a href=\"u\" title=\"title\">t</a></p>");
    check("<https://x.com>", "<p><a href=\"https://x.com\">https://x.com</a></p>");
    // cmark's URL encoder percent-encodes both pointy brackets. a bare
    // destination may hold a `>` - the definition `[d]:>` and `[a](x>y)` -
    // and a wrapped one a `<` behind a backslash. the round-6 review
    // called `[d]:>` a harmless difference and left it open; it is closed
    check("[d]\n\n[d]:>", "<p><a href=\"%3E\">d</a></p>");
    check("[a](x>y)", "<p><a href=\"x%3Ey\">a</a></p>");
    check("[a](<a\\<b>)", "<p><a href=\"a%3Cb\">a</a></p>");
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
    // the break needs two SPACES right before the newline: trailing
    // tabs are trimmed like trailing spaces, but a tab next to the
    // newline breaks the space run and keeps it a soft break (R3-4)
    check("a\t  \nb", "<p>a<br />\nb</p>");
    check("a  \t\nb", "<p>a\nb</p>");
    check("a \t \nb", "<p>a\nb</p>");
    check("a\t\t\nb", "<p>a\nb</p>");
    check("a\tx\t\nb", "<p>a\tx\nb</p>");
}

// ---- regressions found in review (REVIEW.md), kept as tests ----

#[test]
fn utf8_survives_the_fast_paths() {
    // a perf commit once pushed multi-byte text byte-as-char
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
    // the lazy reference pre-scan must approximate the block structure
    // closely enough that cmark and we agree (REVIEW.md finding 9)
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
    // but a one-line html block is *closed* by its own line: the
    // terminator may sit on the line that opens the block, so the
    // definitions under it are definitions. the scan used to keep the
    // block open and swallow them, which is the common README shape
    // "See [docs]." + "<!-- links -->" + "[docs]: /u" (R5-1)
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
    // the other html block types: the scan tested `rest.first()` for
    // `?` and `!` while rest always starts with `<`, so those branches
    // were dead and the scan saw no PI, CDATA or declaration block at
    // all - it collected the definitions *inside* them (R5-1 again)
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
    // a definition inside a list item is consumed like any other: the
    // item keeps no text for it, and a one-line item that is only a
    // definition renders empty (the inline fast path must not print it)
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
    // a definition cannot interrupt a paragraph, and the line under a
    // list marker or a blockquote marker continues the paragraph the
    // marker opened. the lazy reference scan used to reset its
    // paragraph state every time it stripped a container prefix, so it
    // registered these and resolved a later `[y]` that cmark leaves
    // literal (R4-4)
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
    // four spaces of indent in front of a block marker makes it a lazy
    // continuation line, not a block start: the paragraph above it stays
    // open and the definition under it is paragraph text. round 5 found
    // this by way of the html fix - once a one-line `<!-- x -->` stopped
    // swallowing the lines after it, an *indented* one started leaking
    // definitions it should have hidden
    check(
        "p\n    > q\n[y]: /u\n\n[y]",
        "<p>p\n&gt; q\n[y]: /u</p>\n<p>[y]</p>",
    );
    check(
        "p\n    - x\n[y]: /u\n\n[y]",
        "<p>p\n- x\n[y]: /u</p>\n<p>[y]</p>",
    );
    // a whitespace-only line is not a lazy continuation: it ends the
    // paragraph, and the definition under it is a definition. the scan
    // used to run its lazy test on the blank line too and keep the
    // paragraph open past it
    check("[y]\n    \n[y]:*", "<p><a href=\"*\">y</a></p>");
    // the lazy test measures *visual* columns: a tab is four columns of
    // indent in one byte, and testing the byte offset instead let a
    // tab-indented `>` line start a block the spec says it cannot
    check(
        "\x03- \n\t> <!-- x -->\n[y]: /u#\n",
        "<p>\x03-\n&gt; <!-- x -->\n[y]: /u#</p>",
    );
    // and a container's content column is what the lazy test measures
    // against: four spaces inside an item whose content starts at
    // column 2 is still item content, so the `>` there is a real
    // blockquote with a real definition in it
    check(
        "- [y]\n    >[y]:*",
        "<ul>\n<li><a href=\"*\">y</a>\n<blockquote>\n</blockquote>\n</li>\n</ul>",
    );
    // three levels deep, where a missed forward reference is most
    // visible: the definition is a lazy continuation of the innermost
    // item's paragraph, so `[x]` never resolves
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
    // badge syntax: an image inside a link is opaque to the link's
    // emphasis pass; delimiters inside its alt never pair with
    // delimiters outside it (regression from the arena refactor)
    check("[![*a](i) b*](u)", "<p><a href=\"u\"><img src=\"i\" alt=\"*a\" /> b*</a></p>");
    check("**[![**a](i)**](u)", "<p>**<a href=\"u\"><img src=\"i\" alt=\"**a\" />**</a></p>");
    check("![*a![*a](u)*](u)*", "<p><img src=\"u\" alt=\"a*a\" />*</p>");
    check(
        "> [![badge *beta](b.svg) docs*](u)",
        "<blockquote>\n<p><a href=\"u\"><img src=\"b.svg\" alt=\"badge *beta\" /> docs*</a></p>\n</blockquote>",
    );
    // the same opacity, for the case round 4 found: it only held for the
    // first closer that searched back past the child. the child-range
    // pointer was shared between searches and the first walk popped it,
    // so the next closer reached inside the image and paired across the
    // boundary - eating alt text and closing an <em> that never opened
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
    // a definition is consumed, so a blank line in front of one did not
    // separate two blocks of the item: the list stays tight. it loosens
    // when the blank line separates two items, or when real content
    // (even indented code) follows the definition inside the item.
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
    // once a pair matches, its opener and everything between it and
    // the closer leave the parent's delimiter stack (cmark moves those
    // nodes into the new emphasis node). a run that closes one pair
    // and opens another must keep its hop target, or a later closer
    // reaches inside the captured range and the tags misnest (R3-3)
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
    // the lazy definition scan latches once per document, so descending
    // into a copied item buffer must not suppress it: a definition at
    // the bottom of a README resolves from any depth of list (R3-2)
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
    // a cached terminator behind the opener is stale: an earlier
    // construct already passed it, so it must not close this one (the
    // cursor once returned it and the node ended before it started)
    check(
        "a <!-- one --> b --> c <!-- two",
        "<p>a <!-- one --> b --&gt; c &lt;!-- two</p>",
    );
    check("a <?x?> b ?> c <?y", "<p>a <?x?> b ?&gt; c &lt;?y</p>");
    // a declaration's terminator is the first `>` in the span and a
    // line break is just another character before it: an earlier round
    // rejected a declaration whose `>` sat on a later line, which
    // cmark and the spec both accept (R4-3)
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
    // the marker-escape scheme must not leak into percent-encoded
    // URLs (R2-6): destinations fold the escape pairs back before
    // encoding, so a literal \x01 stays %01 and \x02 stays %02
    check("[a](<\x01b>)", "<p><a href=\"%01b\">a</a></p>");
    check("[c](\x02)", "<p><a href=\"%02\">c</a></p>");
    check("[d](\x01)", "<p><a href=\"%01\">d</a></p>");
    // raw control bytes in text pass through as they did
    check("a\u{3}b", "<p>a\u{3}b</p>");
    // lazy markers still strip and literal line-start control bytes
    // still survive (the round-1 guarantees, re-checked)
    check("a\n\x01# b", "<p>a\n\u{1}# b</p>");
    // the lazy marker is the two-byte pair \x01\x00, so a lazy
    // continuation line that itself begins with a raw control byte no
    // longer reads as an escape pair (R2-6, R3-7): the marker strips
    // and the byte survives, exactly as cmark renders it
    check("> a\n\x03b", "<blockquote>\n<p>a\n\u{3}b</p>\n</blockquote>");
    check("> a\n\x01b", "<blockquote>\n<p>a\n\u{1}b</p>\n</blockquote>");
    check("> a\n\x02b", "<blockquote>\n<p>a\n\u{2}b</p>\n</blockquote>");
    // a lazy line that starts a block (so it carries a marker) inside a
    // single-paragraph list item reaches the output with the marker
    // still on it: unmark strips it there too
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
    // R6-4: the type-6 check returned 0 as soon as a block-tag *prefix*
    // (header, table, li, p) was not followed by a delimiter, and never
    // tried type 7 - so every custom element whose name begins with a block
    // tag name rendered as paragraph text. `<custom-el>` worked from the
    // start, and `<table-of-contents>` is a name real documents use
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
    // spec 4.5: a backtick fence's info string may not contain a backtick,
    // so "``` t`" is paragraph text. blocks() and the fence closer already
    // knew that; starts_block() did not, and a list item opening with such
    // a line took the block path and rendered `<li>\n` where cmark keeps
    // the item tight - the shape that made this file's own round-6 review
    // text differ from cmark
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
    // R6-5: a definition that is an item's whole content. round 3 made
    // blocks() consume it and left the pre-scan blind to it, so the
    // forward reference above stayed text
    check("[d]\n- [d]: /u", "<p><a href=\"/u\">d</a></p>\n<ul>\n<li></li>\n</ul>");
    check("[d]\n\n1. [d]: /u", "<p><a href=\"/u\">d</a></p>\n<ol>\n<li></li>\n</ol>");
    // the wrapped form, whose destination is on the next line
    check("[d]\n- [d]:\n  /u", "<p><a href=\"/u\">d</a></p>\n<ul>\n<li></li>\n</ul>");
    // R5-1's remaining gaps. a definition inside a comment inside an item
    // is inside the comment, and the scan used to collect it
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
    // four-space indented code the scan used to assume
    check("[d]\n- a\n\n    [d]: /u", "<p><a href=\"/u\">d</a></p>\n<ul>\n<li>a</li>\n</ul>");
    check(
        "[d]\n- a\n\n      [d]: /u",
        "<p>[d]</p>\n<ul>\n<li>\n<p>a</p>\n<pre><code>[d]: /u\n</code></pre>\n</li>\n</ul>",
    );
}

#[test]
fn type1_block_ends_at_any_of_the_four_closing_tags() {
    // cmark's type-1 end condition is `</` plus *any* of script, pre,
    // textarea or style - not only the name that opened the block, which
    // is what we required. `<style` opened and `</pre>` closes it, and the
    // shape round 7 hit was `<pre </script>`: the block ends on its own
    // opening line, so the blank line after it renders as nothing, while
    // holding the block open past the line emitted an extra newline
    check("<pre </script>", "<pre </script>");
    check("<pre\n</script>\nx", "<pre\n</script>\n<p>x</p>");
    check("<style\n</pre>\nx", "<style\n</pre>\n<p>x</p>");
    // with none of the four present the block still runs to the end of the
    // document
    check("<pre\nzzz", "<pre\nzzz");
}

#[test]
fn an_empty_item_takes_an_indented_marker_as_a_sibling() {
    // an item whose marker line was empty holds no content, so nothing can
    // nest inside it and a marker at its content column is the next item
    // of the same list. we closed the list there and started a second one
    // (round 7: `-\n\n  -` is one list with two empty items)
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
    // cmark keeps whatever whitespace follows the four columns of code
    // indent as written, so a tab there survives into the code content;
    // the container strippers used to rewrite all of it as spaces, and
    // counted tab stops from the stripped copy instead of the line
    // (round 8: the tab columns in `> > \t]` and `1. >\t ]` are what make
    // them code)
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
    // `-     code` is an item whose first block is indented code - the
    // five spaces are content, not separation - and a code block takes no
    // lazy continuation line, so the unindented line under it closes the
    // item. the paragraph test was run on the raw content instead of the
    // re-indented one, so it saw a paragraph and absorbed the line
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
    // the separator run between a list marker and its content is measured
    // in columns, with a tab advancing to the next four-column stop. the
    // block stage used list_marker's *byte* offset as the column, so every
    // block inside such an item rendered two spaces deeper than cmark, and
    // a definition at the end of one was not recognized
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
    // still open, and pinned as open: one tab shared by two container
    // levels (`-\t- a` with `\t\tb` under it) keeps two spaces of indent
    // where cmark spends the same tab on both levels and drops them
    check(
        "-\t- a\n\t\tb",
        "<ul>\n<li>\n<ul>\n<li>a\n  b</li>\n</ul>\n</li>\n</ul>",
    );
}

#[test]
fn pathological_inputs_terminate() {
    // each of these was quadratic-to-cubic (seconds) or overflowed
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
        // R6-1: this aborted the process (a stack overflow, not a panic)
        // past ~50000 levels on a 2 MB thread and ~150000 on the main one
        ("![".repeat(150000) + "a" + &"](u)".repeat(150000)),
        // R6-2: the shapes round 6 found quadratic. the first two were
        // 3.7s at 300 KB and 2.8s at 160 KB, and the badge flood had been
        // quadratic and unpinned since round 2 (5.3s at 260 KB here)
        ("*a ".repeat(50000) + "b" + &" a*".repeat(50000)),
        ("_".repeat(32001) + "a" + &"*\\(_".repeat(32001)),
        ("**".repeat(36000) + "a" + &"!`***".repeat(36000)),
        ("***".repeat(29000) + "a" + &"]<a@b.c*".repeat(29000)),
        ("*[_a".repeat(26000) + &"_](u)*".repeat(26000)),
        // the two shapes round 3 found by sweeping 600 patterns: both
        // are harmless below ~10000 tokens and quadratic above
        (")\\````".repeat(13000)),
        ("**".repeat(20001) + "a" + &"`**".repeat(20001)),
    ];
    for c in &cases {
        let t = std::time::Instant::now();
        // two of these nest to MAX_DEPTH, and a debug build's stack
        // frames are several times the release ones (release needs
        // ~0.5 MB, debug would blow the test thread's stack), so each
        // conversion runs on a thread with room for either
        let (c, len) = (c.clone(), c.len());
        let out = std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(move || to_html(&c))
            .expect("spawn")
            .join()
            .unwrap_or_else(|e| std::panic::resume_unwind(e));
        assert!(!out.is_empty());
        // release gets a bound tight enough that a shape losing an
        // exponent trips the test (the slowest case here is ~320ms,
        // so this is ~6x of it, with room for a loaded machine);
        // debug builds are ~30x slower, so they keep a loose
        // termination/panic bound instead
        let bound = if cfg!(debug_assertions) { 120 } else { 2 };
        assert!(
            t.elapsed().as_secs() < bound,
            "slow: {} bytes ({:?})",
            len,
            t.elapsed()
        );
    }
}

/// R6-1, the availability blocker: no input may need more stack than a
/// plain conversion does. The payload walk (inline::recycle) took one call
/// frame per nesting level of a link/image chain, so
/// `"!["*n + "a" + "](u)"*n` aborted the process at 50000 levels on a 2 MB
/// thread and at 150000 on the 8 MB main one. An abort is not a panic:
/// `catch_unwind` cannot recover a stack overflow, so one comment-sized
/// payload took down every request sharing the process. The walk is
/// iterative now and every recursion left in the crate is bounded by
/// MAX_DEPTH, so these chains run on a 64 KB stack - a 400000-level chain
/// fits in less stack than a paragraph of prose needs.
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

/// what the inline depth cap actually costs: past MAX_DEPTH the emphasis
/// pass stops descending into a container's children, so delimiters at the
/// bottom of a deeper chain stay literal where cmark resolves them. the
/// nesting itself is exact at any depth (see the test above); this is the
/// one place inline depth and cmark part company, and it is 1000 levels
/// deep, so it is pinned rather than fixed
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

/// the best (shortest) of `reps` conversions of `s`, in nanoseconds.
/// a timing guard runs on a busy machine, and scheduler interference
/// only ever *adds* time to a run, so the shortest sample is the
/// stable estimate; a median still carries the noise of the worst half
/// the reps run on a thread with room for the deep-nesting shapes: the
/// test harness thread's stack is smaller than a process main thread's,
/// and while no input needs much of it any more (R6-1), the block-stage
/// recursion still wants more than a page for a 1000-level container
/// chain. the spawn is outside the timed region, so it costs the
/// measurement nothing
fn best(s: &str, reps: usize) -> u128 {
    timed(s, reps).0
}

/// the same timings as `best`, plus their median. the gap between the
/// shortest sample and the median is the load signal: idle, the samples
/// agree to a few percent; under contention some get preempted and the
/// median runs away from the minimum. the minimum on its own cannot see
/// load - the prose control measured 479us under four busy loops
/// against 468us idle, because with enough samples one of them lands in
/// a gap - and unlike a growth ratio, this signal only ever measures the
/// machine, never the code under test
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
/// buffer: 0.5, 1, 2, 4, 8 and 16ms on the box these bounds were set on,
/// which is the whole range the shapes in the table live in
const RUNGS: [usize; 6] = [1, 2, 4, 8, 16, 32];

/// the machine reference: `passes` copies of a 4 MB buffer, each followed
/// by a checksum over the copy, timed at every rung above. no fastmd code
/// runs here, so no build of this crate can make it faster or slower: it
/// measures the machine and nothing else. returns (best, median) per rung.
///
/// round 5 used prose as the reference and round 6 found two holes in that
/// (R6-3). prose is the thing under test, so scaling every bound by its
/// time hides a uniform slowdown, and past 2.2x turns one into a skip
/// instead of a failure. and one run length cannot see the other hole:
/// contention inflates a run in proportion to how long it is exposed, so
/// on a busy box a 1ms sample still finds a gap while the 2ms sample next
/// to it does not, and the guard reads that as 3.5x growth on a linear
/// shape. measured with four busy loops on four pinned cores: `emphasis
/// pairs` reported 1048us -> 3718us while a single 12ms reference measured
/// spread 1.01 and growth 1.99, perfectly clean, because both of its runs
/// were long enough to be inflated *equally*. a ladder of doubling rungs
/// sees it: each rung is exactly twice the work of the one before, so a
/// ratio over ~2.6 says runs of that length are losing time the shorter
/// ones are not, which is the machine talking, not the shape.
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
    // timing guard. what round 3 caught this test doing wrong, fixed:
    // every size comes from the shape's own generator (small.repeat(2)
    // doubles the *text* of a nested shape, not its depth, so it timed
    // a linear thing and called that a pass), each timing is the best
    // of several runs (interference only ever adds time, so the
    // shortest sample is the stable one), and n is big enough that the
    // smaller input costs milliseconds rather than timer noise. the
    // growth cap is what a shape may show when its parameter doubles:
    // 3.0 for anything that should be linear (quadratic would be 4.0),
    // higher for the shapes that are knowingly not linear, with why
    // they are not noted next to them.
    //
    // what round 4 caught still missing, also fixed now: a growth cap
    // alone cannot see a constant factor, so round 2's badge-flood
    // slowdown (131ms -> 472ms on an already quadratic shape) sailed
    // through - hence the absolute bound per shape. absolute bounds
    // are machine dependent, so they are scaled by a machine reference
    // measured in the same run.
    //
    // what the bounds are *not*: they are calibrated to this build, so
    // they catch a constant factor that appears from here on, not one
    // that is already in the baseline. round 2's badge slowdown was
    // 3.2x at this size, and the current baseline is the *slow* side of
    // it - a bound tight enough to fail e9e8d13 would fail today's build
    // too. the bound is a ratchet, not a memory.
    //
    // and on a fully loaded machine the guard can still report failures
    // it cannot attribute: contention makes individual timings inflate
    // unevenly, so a row can trip twice in a row on a busy core. the
    // printed reference spread and growth are the tell - if several
    // unrelated shapes move at once and either is over its bound, re-run
    // pinned to an idle core before believing it.
    if cfg!(debug_assertions) {
        return; // debug timings are dominated by unoptimized scanning
    }
    // the machine reference (see `machine`): its best sample says how fast
    // this box is, and its spread and its growth for a doubled pass count
    // say whether anything measured here can be trusted at all. prose,
    // which used to do this job, is a row in the table instead - so a
    // constant factor on the most common path fails the guard rather than
    // rescaling every other bound out of sight (R6-3)
    // the longest rung took 15.5ms on the box these bounds were set on;
    // twice that time doubles every bound here, and half of it halves them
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
        // inline floods that used to be quadratic before the arena
        ("emphasis pairs", |n| "*a* ".repeat(n), 25000, 3.0, 11000),
        ("emphasis openers", |n| "*a".repeat(n), 25000, 3.0, 7000),
        ("link tail flood", |n| "[](".repeat(n), 25000, 3.0, 6000),
        ("autolink flood", |n| "<http://".repeat(n), 25000, 3.0, 4000),
        ("bracket flood", |n| "[".to_string() + &"][[".repeat(n), 12500, 3.0, 60000),
        // emphasis runs broken by an escape: each `***` pairs with the
        // run after it, so the closer search hops through the earlier
        // pairs. it has to stop at the class floor on every hop, or the
        // walk is O(n) per closer (R4-2, 1.36s -> 5ms at n=40000)
        ("escaped-star emphasis flood", |n| "***\\".repeat(n), 20000, 3.0, 8000),
        ("star-bracket emphasis flood", |n| "***]***".repeat(n), 10000, 3.0, 6000),
        // `<` openers with a `>` far behind: each one is an autolink
        // candidate that must die at the next `<` rather than after a
        // full scan of the rest of the span (R4-6, 0.28s -> 10ms)
        ("autolink candidate flood", |n| {
            "__<?".repeat(n) + "a" + &"]]>".repeat(n)
        }, 20000, 3.0, 16000),
        // the round 5 link-tail family: a destination whose parens
        // never balance used to scan to the end of the span per
        // candidate (cmark bounds the depth at 32), and a resolved
        // link used to re-walk the whole opener stack to deactivate
        // earlier ones
        ("unbalanced link tail flood", |n| "(](u)[x]".repeat(n), 10000, 3.0, 19000),
        ("dead opener link flood", |n| "[]()[".repeat(n), 10000, 3.0, 4000),
        // container chains: past MAX_DEPTH the markers become text, so
        // the growth is linear in size again - but each level still
        // re-copies the rest of the buffer through the scratch, and
        // that allocator-bound work measures 2.1-3.0x here. the cap
        // sits under the quadratic 4.0 so a real quadratic growth in
        // one of these still fails (round 4: a 4.0 cap is exactly the
        // number it is supposed to catch)
        ("deep list chain", |n| "- ".repeat(n) + "a", 2000, 3.5, 40000),
        ("deep blockquote chain", |n| "> ".repeat(n) + "a", 4000, 3.8, 85000),
        ("deep quote-list chain", |n| "> - ".repeat(n) + "a", 2500, 3.5, 150000),
        ("ordered chain (one line)", |n| "1. ".repeat(n), 2000, 3.8, 75000),
        // the two shapes that were quadratic and unpinned until round 6
        // fixed the cause: a chain of nested emphasis pairs, and the
        // `_`/`*\(` shape whose cost switched on at particular n. both
        // were the captured-range post-pass in process_emphasis re-walking
        // every matched pair's interior, O(n) per level
        ("nested emphasis chain", |n| {
            "*a ".repeat(n) + "b" + &" a*".repeat(n)
        }, 25000, 3.0, 10000),
        ("underscore paren flood", |n| {
            "_".repeat(n) + "a" + &"*\\(_".repeat(n)
        }, 32001, 3.0, 14000),
        // the R6-1 shape: a chain of nested images. it is in the table so
        // its cost cannot creep back up, and in
        // `deep_inline_nesting_needs_no_stack` so its stack cannot
        ("deep image chain", |n| {
            "![".repeat(n) + "a" + &"](u)".repeat(n)
        }, 25000, 3.0, 12000),
        // plain prose, the shape the bounds used to be scaled by. it is a
        // row now (R6-3): scaling every bound by prose time meant a
        // constant factor on the most common path in the world could not
        // fail the guard, it just moved the goalposts
        ("prose", |n| "the quick brown fox jumps over the lazy dog ".repeat(n), 50000, 3.0, 5000),
        // the two shapes still superlinear, pinned so a fix shows up here
        // and a worse shape cannot silently return. they carry about 3x
        // absolute slack rather than the 4x of the linear rows because the
        // thing they are held against is a constant factor on top of a
        // growth that already passes: round 2's badge slowdown was
        // 131ms -> 472ms, a 3.6x that no growth cap can see
        // an escaped backtick leaves an unmatched run of 2 behind, and
        // every later run is 3 long, so each code span search walks to the
        // end of the span for a closer that never comes. cmark gives up on
        // a run once and steps past it, so it is linear here and we are
        // not; this is the shape that was quadratic from round 2 through
        // round 6 and still is
        ("escaped backtick flood", |n| ")\\````".repeat(n), 3000, 5.5, 195000),
        // linear in size times linear in container depth: doubling the
        // depth doubles the size as well, so 8x is the expected growth.
        // the indented shape measures 7.9-8.7x and the marker shape
        // 15.9-16.6x (its per-column markers cost more than the
        // size x depth model predicts), and round 4's complaint about
        // the old caps was that they sat on top of the measurement, so
        // these two carry about 25% of slack rather than 10%
        ("indented nested list", |n| {
            (0..n).map(|i| " ".repeat(2 * i) + "- a\n").collect()
        }, 200, 11.0, 220000),
        // same, with a marker per column instead of per level
        ("marker nested list", |n| format!("{}a", "  - ".repeat(n)).repeat(n), 200, 11.0, 500000),
        // two shapes from round 4's sweep that round 5's link-tail
        // fixes made linear: the destination depth bound and the
        // deactivation watermark. they stay in the table, now under
        // the linear cap, so the fix cannot quietly walk back
        ("def-line bracket flood", |n| {
            "  [x]: /u\n[".repeat(n)
        }, 4000, 3.0, 3500),
        ("cdata tail flood", |n| "](u)<?<![CDATA[".repeat(n), 4000, 3.0, 5000),
        // the third shape of that sweep: a chain of nested images. the
        // alt used to be rendered by recursing per level and the link
        // pass re-marked the node tail per link, both quadratic; it is
        // linear now, so it sits under the linear cap with a bigger n
        ("image tail flood", |n| {
            "![ \n".repeat(n) + "a" + &"](u)".repeat(n)
        }, 20000, 3.0, 12000),
        // the rest of the round-5 link-tail family, all linear now
        ("def-line bracket flood bare", |n| "[x]: /u\n[".repeat(n), 10000, 3.0, 8000),
        ("def-line paren flood", |n| {
            "[x]: /u\n([".repeat(n) + "a" + &"-->[x]".repeat(n)
        }, 8000, 3.0, 14000),
        ("def-line image flood", |n| "[x]: /u\n__![".repeat(n), 10000, 3.0, 10000),
        ("comment tail link flood", |n| {
            "([x]".repeat(n) + "a" + &"<!-- c -->\n](u)<".repeat(n)
        }, 10000, 3.0, 15000),
        ("autolink bracket flood", |n| "<http://](u)[[".repeat(n), 10000, 3.0, 8000),
        // three shapes from round 5's sweep that were *not* in the
        // link-tail family: emphasis runs either side of a marker,
        // quadratic for the same reason the badge flood was. round 6's
        // post-pass removal made two of them linear (0.67s -> 1.0ms and
        // 0.87s -> 1.8ms at ~300 KB) and left the third at 3.7x
        ("star backtick tail flood", |n| {
            "**".repeat(n) + "a" + &"!`***".repeat(n)
        }, 20000, 3.0, 6000),
        ("autolink star flood", |n| {
            "***".repeat(n) + "a" + &"]<a@b.c*".repeat(n)
        }, 20000, 3.0, 10000),
        ("quote-list star flood", |n| {
            "__1. <http://".repeat(n) + "a" + &"__".repeat(n)
        }, 3000, 5.5, 190000),
        // the badge flood (`*[_a` + `_](u)*` repeated) had been quadratic
        // since round 2, unpinned by a 5.5x cap because a growth cap on a
        // known-quadratic shape cannot see a constant factor. it is
        // linear now - the same post-pass was the cause - so it moves
        // under the linear cap at 20x the size, where a constant factor
        // has nowhere to hide either
        ("badge emphasis flood", |n| {
            "*[_a".repeat(n) + &"_](u)*".repeat(n)
        }, 20000, 3.0, 20000),
    ];
    // every shape is measured even when one fails, and the whole table
    // prints with `cargo test --release -- --nocapture`, so a cap that
    // is too tight (or a fix that made room to tighten one) is visible
    let mut rows = Vec::with_capacity(cases.len());
    let mut fails = Vec::new();
    // the growth of the rows that must be linear, printed as the reader's
    // own tell: a single regressed shape cannot move a median of
    // twenty-odd, while a busy machine inflates all of them at once. the
    // guard no longer *decides* on it (the machine reference above does),
    // because on the round-1 build most of these shapes are quadratic, so
    // the median sits at 4x and a median-based skip would skip the build
    // with the most regressions
    let mut linear = Vec::new();
    // what a row failed on, so a second timing can confirm it
    let mut tripped: Vec<usize> = Vec::new();
    // one pass over the table: measure, then say what (if anything) the
    // row failed on. the verdict is a string rather than a push into
    // `fails` so a row can be re-timed below before it counts
    let mut verdict: Vec<Option<String>> = Vec::with_capacity(cases.len());
    for (what, gen, n, cap, abs_us) in cases {
        let (a, b) = (gen(*n), gen(n * 2));
        // the same number of reps at both sizes: with 5 at n and 3 at
        // 2n, the 2n minimum is the noisier of the two, and on a busy
        // machine that asymmetry alone pushed linear shapes to 3-4x
        // (round 4: 30/30 runs failed with four cores loaded). equal
        // reps is what makes the ratios mean the same thing idle and
        // loaded, so no shape-dependent skip is needed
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
        if t1 <= 300_000 {
            // not a load question, and a re-timing cannot fix it: the row
            // is mis-sized, so it counts at once rather than going through
            // the retry below (round 6 saw a row that was too small to
            // time come back as "clean on a re-timing")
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
    // a row that trips is timed again before it counts. on a shared
    // machine one unlucky sample can push a single row over its cap
    // while the rest of the table stays clean (the median below can be
    // a fair signal and one row still catch a scheduler hiccup), and a
    // real regression trips twice. the retry is the same shape with
    // more reps, so it is the more optimistic of the two readings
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
    // the reference again now the table is measured: contention that
    // starts partway through, or that happened to miss the first
    // window, still shows up as samples spreading out or as the longer
    // run losing more time to the scheduler than the shorter one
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
    // the median growth is printed, not acted on (see the note on `linear`
    // above). what the guard does about load is read the machine reference
    // twice, before the table and after it, and re-time any row that trips.
    // under *sustained* load a busy machine and a slower shape still look
    // alike for a single row, so the guard shows its working and the reader
    // decides: a real regression leaves the median at ~2.0 and names one or
    // two shapes; contention that is heavy enough to matter moves the
    // reference's spread or growth (skipped above) or shows up as several
    // unrelated shapes tripping at once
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

#[test]
fn raw_html_token_fuzz_never_panic() {
    // the round-3 panic needed a closed construct, then a stray
    // terminator, then an unclosed opener of the same kind, all in one
    // span: 31 bytes of single-character noise never builds that, so
    // this generator works in construct-sized tokens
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
    // deterministic fuzz over a markdown-heavy alphabet
    // `?` is included so the corpus produces `<!--`, `<?` and
    // `<![CDATA[` constructs whose terminators may land on a later
    // line - the case a line-local scan used to get wrong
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

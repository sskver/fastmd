//! GFM table tests: every expected string is cmark-gfm 0.29 output (`-e table --unsafe`)

use super::{to_html, to_html_opt, Options};

fn gfm(src: &str) -> String {
    to_html_opt(src, &Options { tables: true, ..Default::default() })
}

#[test]
fn tables_match_cmark_gfm() {
    let cases: &[(&str, &str)] = &[
        ("| a | b |\n|---|:-:|\n| 1 | 2 |", "<table>\n<thead>\n<tr>\n<th>a</th>\n<th align=\"center\">b</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>1</td>\n<td align=\"center\">2</td>\n</tr>\n</tbody>\n</table>\n"),
        ("a | b\n--|--\n1 | 2", "<table>\n<thead>\n<tr>\n<th>a</th>\n<th>b</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>1</td>\n<td>2</td>\n</tr>\n</tbody>\n</table>\n"),
        ("a\n-|-", "<p>a\n-|-</p>\n"),
        ("a | b\n---|---\n1\n1|2|3", "<table>\n<thead>\n<tr>\n<th>a</th>\n<th>b</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>1</td>\n<td></td>\n</tr>\n<tr>\n<td>1</td>\n<td>2</td>\n</tr>\n</tbody>\n</table>\n"),
        ("x\ny | z\n-|-\nrow\n\nfoo", "<p>x</p>\n<table>\n<thead>\n<tr>\n<th>y</th>\n<th>z</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>row</td>\n<td></td>\n</tr>\n</tbody>\n</table>\n<p>foo</p>\n"),
        ("| a |\n| - |\n> q", "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n</table>\n<blockquote>\n<p>q</p>\n</blockquote>\n"),
        ("| a | b |\n|---|---|\n| `x|y` | \\| z |", "<table>\n<thead>\n<tr>\n<th>a</th>\n<th>b</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>`x</td>\n<td>y`</td>\n</tr>\n</tbody>\n</table>\n"),
        ("| a |\n|---|\n| b |\n# h", "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>b</td>\n</tr>\n</tbody>\n</table>\n<h1>h</h1>\n"),
        ("|a|\n|-|\n|b|\n- li", "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>b</td>\n</tr>\n</tbody>\n</table>\n<ul>\n<li>li</li>\n</ul>\n"),
        ("| a | b |\n| --- |", "<p>| a | b |\n| --- |</p>\n"),
        ("|a|\n|:-|\n|b|", "<table>\n<thead>\n<tr>\n<th align=\"left\">a</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td align=\"left\">b</td>\n</tr>\n</tbody>\n</table>\n"),
        ("a\n-", "<h2>a</h2>\n"),
        ("|a|\n-", "<h2>|a|</h2>\n"),
        ("a\n|-|", "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n</table>\n"),
        ("a\n:-:", "<table>\n<thead>\n<tr>\n<th align=\"center\">a</th>\n</tr>\n</thead>\n</table>\n"),
        ("|a|\n|-|\n|b|\n\n|c|", "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>b</td>\n</tr>\n</tbody>\n</table>\n<p>|c|</p>\n"),
        ("|a|\n|-|\n|b|\nplain", "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>b</td>\n</tr>\n<tr>\n<td>plain</td>\n</tr>\n</tbody>\n</table>\n"),
        ("|a|\n|-|\n|b|\n    code", "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>b</td>\n</tr>\n</tbody>\n</table>\n<pre><code>code\n</code></pre>\n"),
        ("|a|\n|-|\n|b|\n2. x", "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>b</td>\n</tr>\n</tbody>\n</table>\n<ol start=\"2\">\n<li>x</li>\n</ol>\n"),
        ("|a|\n|-|\n|b|\n<div>", "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>b</td>\n</tr>\n</tbody>\n</table>\n<div>\n"),
        ("|a|\n|-|\n|b|\n---", "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>b</td>\n</tr>\n</tbody>\n</table>\n<hr />\n"),
        ("|a|\n|-|\n|b|\n===", "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>b</td>\n</tr>\n<tr>\n<td>===</td>\n</tr>\n</tbody>\n</table>\n"),
        ("> |a|\n> |-|\n> |b|", "<blockquote>\n<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>b</td>\n</tr>\n</tbody>\n</table>\n</blockquote>\n"),
        ("- |a|\n  |-|\n  |b|", "<ul>\n<li>\n<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>b</td>\n</tr>\n</tbody>\n</table>\n</li>\n</ul>\n"),
        ("|a|b|\n|-|-|\n|*x|y*|", "<table>\n<thead>\n<tr>\n<th>a</th>\n<th>b</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>*x</td>\n<td>y*</td>\n</tr>\n</tbody>\n</table>\n"),
        ("|a|\n|--  --|", "<p>|a|\n|--  --|</p>\n"),
        ("| a |\n| - |\n|  |", "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td></td>\n</tr>\n</tbody>\n</table>\n"),
        ("|a|\n|-|\n|", "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n</table>\n<p>|</p>\n"),
        ("|a|\n|-|\n||", "<table>\n<thead>\n<tr>\n<th>a</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td></td>\n</tr>\n</tbody>\n</table>\n"),
        ("- a\n  |h|\n  |-|\n  |r|", "<ul>\n<li>a\n<table>\n<thead>\n<tr>\n<th>h</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>r</td>\n</tr>\n</tbody>\n</table>\n</li>\n</ul>\n"),
        ("- a\n|-|", "<ul>\n<li>a\n|-|</li>\n</ul>\n"),
        ("- a\n  |h|\n  |-|\n- b", "<ul>\n<li>\n<p>a</p>\n<table>\n<thead>\n<tr>\n<th>h</th>\n</tr>\n</thead>\n</table>\n</li>\n<li>\n<p>b</p>\n</li>\n</ul>\n"),
        ("- |h|\n  |-|\n  text\n- b", "<ul>\n<li>\n<table>\n<thead>\n<tr>\n<th>h</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td>text</td>\n</tr>\n</tbody>\n</table>\n</li>\n<li>b</li>\n</ul>\n"),
        ("|a|b|\n|:-|-:|\n|1|2|\n|3|4|", "<table>\n<thead>\n<tr>\n<th align=\"left\">a</th>\n<th align=\"right\">b</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td align=\"left\">1</td>\n<td align=\"right\">2</td>\n</tr>\n<tr>\n<td align=\"left\">3</td>\n<td align=\"right\">4</td>\n</tr>\n</tbody>\n</table>\n"),
        ("| a | b |\n|:-:|:-:|\n| `c` | *d* |", "<table>\n<thead>\n<tr>\n<th align=\"center\">a</th>\n<th align=\"center\">b</th>\n</tr>\n</thead>\n<tbody>\n<tr>\n<td align=\"center\"><code>c</code></td>\n<td align=\"center\"><em>d</em></td>\n</tr>\n</tbody>\n</table>\n"),
    ];
    for (src, want) in cases {
        assert_eq!(&gfm(src), want, "input {src:?}");
    }
}

#[test]
fn task_lists_match_cmark_gfm() {
    let cases: &[(&str, &str)] = &[
        ("- [ ] a\n- [x] b\n- [X] c", "<ul>\n<li><input type=\"checkbox\" disabled=\"\" /> a</li>\n<li><input type=\"checkbox\" checked=\"\" disabled=\"\" /> b</li>\n<li><input type=\"checkbox\" checked=\"\" disabled=\"\" /> c</li>\n</ul>\n"),
        ("- [ ]", "<ul>\n<li>[ ]</li>\n</ul>\n"),
        ("- [ ] ", "<ul>\n<li><input type=\"checkbox\" disabled=\"\" /> </li>\n</ul>\n"),
        ("- [x]a", "<ul>\n<li>[x]a</li>\n</ul>\n"),
        ("-  [ ] a", "<ul>\n<li><input type=\"checkbox\" disabled=\"\" /> a</li>\n</ul>\n"),
        ("- [ ]  a", "<ul>\n<li><input type=\"checkbox\" disabled=\"\" /> a</li>\n</ul>\n"),
        ("1. [ ] a", "<ol>\n<li><input type=\"checkbox\" disabled=\"\" /> a</li>\n</ol>\n"),
        ("- a\n- [ ] b", "<ul>\n<li>a</li>\n<li><input type=\"checkbox\" disabled=\"\" /> b</li>\n</ul>\n"),
        ("- [ ] a\n\n- [x] b", "<ul>\n<li><input type=\"checkbox\" disabled=\"\" /> \n<p>a</p>\n</li>\n<li><input type=\"checkbox\" checked=\"\" disabled=\"\" /> \n<p>b</p>\n</li>\n</ul>\n"),
        ("- [  ] a", "<ul>\n<li>[  ] a</li>\n</ul>\n"),
        ("- [-] a", "<ul>\n<li>[-] a</li>\n</ul>\n"),
        ("- [ ] *a*", "<ul>\n<li><input type=\"checkbox\" disabled=\"\" /> <em>a</em></li>\n</ul>\n"),
        ("- [ ] a\n  b", "<ul>\n<li><input type=\"checkbox\" disabled=\"\" /> a\nb</li>\n</ul>\n"),
        ("- [x] `c`", "<ul>\n<li><input type=\"checkbox\" checked=\"\" disabled=\"\" /> <code>c</code></li>\n</ul>\n"),
        ("- ![x] a", "<ul>\n<li>![x] a</li>\n</ul>\n"),
        ("* [ ] a\n  * [x] b", "<ul>\n<li><input type=\"checkbox\" disabled=\"\" /> a\n<ul>\n<li><input type=\"checkbox\" checked=\"\" disabled=\"\" /> b</li>\n</ul>\n</li>\n</ul>\n"),
        ("- [ ]\ta", "<ul>\n<li><input type=\"checkbox\" disabled=\"\" /> a</li>\n</ul>\n"),
        ("> - [ ] a", "<blockquote>\n<ul>\n<li>[ ] a</li>\n</ul>\n</blockquote>\n"),
        ("- [ ] # h", "<ul>\n<li><input type=\"checkbox\" disabled=\"\" /> # h</li>\n</ul>\n"),
        ("- [ ]\n  a", "<ul>\n<li>[ ]\na</li>\n</ul>\n"),
        ("- [x]\n\n  a", "<ul>\n<li>\n<p>[x]</p>\n<p>a</p>\n</li>\n</ul>\n"),
        ("- a [ ] b", "<ul>\n<li>a [ ] b</li>\n</ul>\n"),
        ("- [x] - [ ] a", "<ul>\n<li><input type=\"checkbox\" checked=\"\" disabled=\"\" /> - [ ] a</li>\n</ul>\n"),
        ("- [ ] a\n  - [ ] b", "<ul>\n<li><input type=\"checkbox\" disabled=\"\" /> a\n<ul>\n<li><input type=\"checkbox\" disabled=\"\" /> b</li>\n</ul>\n</li>\n</ul>\n"),
        ("-\n  [ ] a", "<ul>\n<li>[ ] a</li>\n</ul>\n"),
        ("- [ ] a\n\n  > q", "<ul>\n<li><input type=\"checkbox\" disabled=\"\" /> \n<p>a</p>\n<blockquote>\n<p>q</p>\n</blockquote>\n</li>\n</ul>\n"),
        ("- [ ] a\n  > q", "<ul>\n<li><input type=\"checkbox\" disabled=\"\" /> a\n<blockquote>\n<p>q</p>\n</blockquote>\n</li>\n</ul>\n"),
        ("- - [ ] x", "<ul>\n<li>\n<ul>\n<li>[ ] x</li>\n</ul>\n</li>\n</ul>\n"),
        ("- a\n  - [ ] x", "<ul>\n<li>a\n<ul>\n<li><input type=\"checkbox\" disabled=\"\" /> x</li>\n</ul>\n</li>\n</ul>\n"),
        ("- [ ] [x]", "<ul>\n<li><input type=\"checkbox\" checked=\"\" disabled=\"\" /> [x]</li>\n</ul>\n"),
        ("- [ ] a [x]", "<ul>\n<li><input type=\"checkbox\" checked=\"\" disabled=\"\" /> a [x]</li>\n</ul>\n"),
        ("[x]\n- [ ] [x]:u", "<p><a href=\"u\">x</a></p>\n<ul>\n<li><input type=\"checkbox\" checked=\"\" disabled=\"\" /> </li>\n</ul>\n"),
        ("- [ ] \n  - b", "<ul>\n<li><input type=\"checkbox\" disabled=\"\" /> \n<ul>\n<li>b</li>\n</ul>\n</li>\n</ul>\n"),
        ("- [ ] \nfoo", "<ul>\n<li><input type=\"checkbox\" disabled=\"\" /> </li>\n</ul>\n<p>foo</p>\n"),
    ];
    for (src, want) in cases {
        assert_eq!(&to_html_opt(src, &Options { tasklists: true, ..Default::default() }), want, "input {src:?}");
    }
}

#[test]
fn safe_output_matches_the_cmark_default() {
    let cases: &[(&str, &str)] = &[
        ("<b>x</b> a <!-- c --> &lt;", "<p><!-- raw HTML omitted -->x<!-- raw HTML omitted --> a <!-- raw HTML omitted --> &lt;</p>\n"),
        ("<div>\nx\n</div>\n\npara <i>t</i>", "<!-- raw HTML omitted -->\n<p>para <!-- raw HTML omitted -->t<!-- raw HTML omitted --></p>\n"),
        ("[a](javascript:alert(1)) [b](JaVaScRiPt:x \"t\") ![i](vbscript:x) [c](file:///x)", "<p><a href=\"\">a</a> <a href=\"\" title=\"t\">b</a> <img src=\"\" alt=\"i\" /> <a href=\"\">c</a></p>\n"),
        ("[d](data:text/html,x) [e](data:image/png;base64,x) [f](DATA:image/gif,x) [g](data:image/svg+xml,x)", "<p><a href=\"\">d</a> <a href=\"data:image/png;base64,x\">e</a> <a href=\"DATA:image/gif,x\">f</a> <a href=\"\">g</a></p>\n"),
        ("[h](data:image/jpeg,x) [w](data:image/webp,x) [x]( javascript:a )", "<p><a href=\"data:image/jpeg,x\">h</a> <a href=\"data:image/webp,x\">w</a> <a href=\"\">x</a></p>\n"),
        ("<javascript:alert(1)> <data:text/html,x> <http://a> <a@b.c>", "<p><a href=\"\">javascript:alert(1)</a> <a href=\"\">data:text/html,x</a> <a href=\"http://a\">http://a</a> <a href=\"mailto:a@b.c\">a@b.c</a></p>\n"),
        ("[r]\n\n[r]: javascript:x \"t\"", "<p><a href=\"\" title=\"t\">r</a></p>\n"),
        ("[a](&#106;avascript:x) [b](java&#x73;cript:y) [c](&#100;ata:text/html,x)", "<p><a href=\"\">a</a> <a href=\"\">b</a> <a href=\"\">c</a></p>\n"),
        ("[a](/javascript:x) [b](http://x/javascript:y) [c](my-file:x)", "<p><a href=\"/javascript:x\">a</a> <a href=\"http://x/javascript:y\">b</a> <a href=\"my-file:x\">c</a></p>\n"),
        ("- <b>x</b>\n\n> <div>\n> y\n> </div>", "<ul>\n<li><!-- raw HTML omitted -->x<!-- raw HTML omitted --></li>\n</ul>\n<blockquote>\n<!-- raw HTML omitted -->\n</blockquote>\n"),
        ("```\n<script>alert(1)</script>\n```\n\n`<b>`", "<pre><code>&lt;script&gt;alert(1)&lt;/script&gt;\n</code></pre>\n<p><code>&lt;b&gt;</code></p>\n"),
        ("![a <b> c](u)", "<p><img src=\"u\" alt=\"a &lt;b&gt; c\" /></p>\n"),
    ];
    for (src, want) in cases {
        assert_eq!(&to_html_opt(src, &Options { safe: true, ..Default::default() }), want, "input {src:?}");
    }
}

#[test]
fn safe_mode_is_off_by_default() {
    assert_eq!(to_html("<b>x</b> [a](javascript:x)"), "<p><b>x</b> <a href=\"javascript:x\">a</a></p>\n");
}

#[test]
fn tables_are_off_by_default() {
    assert_eq!(to_html("|a|\n|-|\n|b|"), "<p>|a|\n|-|\n|b|</p>\n");
}

#[test]
fn plain_list_and_setext_fixes_found_by_fuzzing_the_extensions() {
    // cmark 0.31.2 output; found by fuzzing the extensions against cmark-gfm
    let cases: &[(&str, &str)] = &[
        ("[x](/u )", "<p><a href=\"/u\">x</a></p>\n"),
        ("[x]( /u\n)", "<p><a href=\"/u\">x</a></p>\n"),
        ("[x](\n/u\n)", "<p><a href=\"/u\">x</a></p>\n"),
        ("[x](/u \"t\" )", "<p><a href=\"/u\" title=\"t\">x</a></p>\n"),
        ("- n\n    code", "<ul>\n<li>n\ncode</li>\n</ul>\n"),
        ("-\t- a\n\t\tb", "<ul>\n<li>\n<ul>\n<li>a\nb</li>\n</ul>\n</li>\n</ul>\n"),
        ("1.\n   a\n\n   b", "<ol>\n<li>\n<p>a</p>\n<p>b</p>\n</li>\n</ol>\n"),
        ("-\n  a\n  - b", "<ul>\n<li>a\n<ul>\n<li>b</li>\n</ul>\n</li>\n</ul>\n"),
        ("- f\n--\n  > q", "<ul>\n<li>f\n--\n<blockquote>\n<p>q</p>\n</blockquote>\n</li>\n</ul>\n"),
        ("- b\n  --\ni", "<ul>\n<li>\n<h2>b</h2>\n</li>\n</ul>\n<p>i</p>\n"),
        ("> b\n> --\ni", "<blockquote>\n<h2>b</h2>\n</blockquote>\n<p>i</p>\n"),
        ("-  a\n  - b", "<ul>\n<li>a</li>\n<li>b</li>\n</ul>\n"),
    ];
    for (src, want) in cases {
        assert_eq!(&to_html(src), want, "input {src:?}");
    }
}
#[test]
fn footnotes_match_cmark_gfm() {
    let cases: &[(&str, &str)] = &[
        ("Ref[^a] and second[^a].\n\n[^a]: First note.\n[^b]: Unused note.", "<p>Ref<sup class=\"footnote-ref\"><a href=\"#fn-a\" id=\"fnref-a\" data-footnote-ref>1</a></sup> and second<sup class=\"footnote-ref\"><a href=\"#fn-a\" id=\"fnref-a-2\" data-footnote-ref>1</a></sup>.</p>\n<section class=\"footnotes\" data-footnotes>\n<ol>\n<li id=\"fn-a\">\n<p>First note. <a href=\"#fnref-a\" class=\"footnote-backref\" data-footnote-backref data-footnote-backref-idx=\"1\" aria-label=\"Back to reference 1\">↩</a> <a href=\"#fnref-a-2\" class=\"footnote-backref\" data-footnote-backref data-footnote-backref-idx=\"1-2\" aria-label=\"Back to reference 1-2\">↩<sup class=\"footnote-ref\">2</sup></a></p>\n</li>\n</ol>\n</section>\n"),
        ("Forward ref[^z] here.\n\n[^z]: Defined later.", "<p>Forward ref<sup class=\"footnote-ref\"><a href=\"#fn-z\" id=\"fnref-z\" data-footnote-ref>1</a></sup> here.</p>\n<section class=\"footnotes\" data-footnotes>\n<ol>\n<li id=\"fn-z\">\n<p>Defined later. <a href=\"#fnref-z\" class=\"footnote-backref\" data-footnote-backref data-footnote-backref-idx=\"1\" aria-label=\"Back to reference 1\">↩</a></p>\n</li>\n</ol>\n</section>\n"),
        ("Dangling[^nope] stays literal.", "<p>Dangling[^nope] stays literal.</p>\n"),
        ("[^a]: note with\n\n    second paragraph.", ""),
        ("[^b]: note ending with list\n\n- item one", "<ul>\n<li>item one</li>\n</ul>\n"),
        ("[^d]: note with\nlazy continuation line.", ""),
        ("[^f]:\ncontent on next line.", "<p>content on next line.</p>\n"),
        ("[^g]: > quote in note.", ""),
        ("Outer[^o].\n\n[^o]: Outer note with Inner[^i] ref.\n\n[^i]: Inner note.", "<p>Outer<sup class=\"footnote-ref\"><a href=\"#fn-o\" id=\"fnref-o\" data-footnote-ref>1</a></sup>.</p>\n<section class=\"footnotes\" data-footnotes>\n<ol>\n<li id=\"fn-o\">\n<p>Outer note with Inner<sup class=\"footnote-ref\"><a href=\"#fn-i\" id=\"fnref-i\" data-footnote-ref>2</a></sup> ref. <a href=\"#fnref-o\" class=\"footnote-backref\" data-footnote-backref data-footnote-backref-idx=\"1\" aria-label=\"Back to reference 1\">↩</a></p>\n</li>\n<li id=\"fn-i\">\n<p>Inner note. <a href=\"#fnref-i\" class=\"footnote-backref\" data-footnote-backref data-footnote-backref-idx=\"2\" aria-label=\"Back to reference 2\">↩</a></p>\n</li>\n</ol>\n</section>\n"),
        ("[^my label]: spaced label.\n\nRefs:[^my label]", "<p>[^my label]: spaced label.</p>\n<p>Refs:[^my label]</p>\n"),
        ("[^d]: first def.\n[^d]: second def.\n\nRef[^d].", "<p>Ref<sup class=\"footnote-ref\"><a href=\"#fn-d\" id=\"fnref-d\" data-footnote-ref>1</a></sup>.</p>\n<section class=\"footnotes\" data-footnotes>\n<ol>\n<li id=\"fn-d\">\n<p>first def. <a href=\"#fnref-d\" class=\"footnote-backref\" data-footnote-backref data-footnote-backref-idx=\"1\" aria-label=\"Back to reference 1\">↩</a></p>\n</li>\n</ol>\n</section>\n"),
        ("Empty[^] ref.\n\n[^]: empty label def.", "<p>Empty[^] ref.</p>\n<p>[^]: empty label def.</p>\n"),
        ("[^ns]:no space.\n\nRef[^ns].", "<p>Ref<sup class=\"footnote-ref\"><a href=\"#fn-ns\" id=\"fnref-ns\" data-footnote-ref>1</a></sup>.</p>\n<section class=\"footnotes\" data-footnotes>\n<ol>\n<li id=\"fn-ns\">\n<p>no space. <a href=\"#fnref-ns\" class=\"footnote-backref\" data-footnote-backref data-footnote-backref-idx=\"1\" aria-label=\"Back to reference 1\">↩</a></p>\n</li>\n</ol>\n</section>\n"),
        ("link-look[^r2](url) and [^r3] start.\n\n[^r2]: two.\n[^r3]: three.", "<p>link-look<a href=\"url\">^r2</a> and <sup class=\"footnote-ref\"><a href=\"#fn-r3\" id=\"fnref-r3\" data-footnote-ref>1</a></sup> start.</p>\n<section class=\"footnotes\" data-footnotes>\n<ol>\n<li id=\"fn-r3\">\n<p>three. <a href=\"#fnref-r3\" class=\"footnote-backref\" data-footnote-backref data-footnote-backref-idx=\"1\" aria-label=\"Back to reference 1\">↩</a></p>\n</li>\n</ol>\n</section>\n"),
        ("Cycle X[^x] Y[^y].\n\n[^x]: x says y[^y].\n\n[^y]: y says x[^x].", "<p>Cycle X<sup class=\"footnote-ref\"><a href=\"#fn-x\" id=\"fnref-x\" data-footnote-ref>1</a></sup> Y<sup class=\"footnote-ref\"><a href=\"#fn-y\" id=\"fnref-y\" data-footnote-ref>2</a></sup>.</p>\n<section class=\"footnotes\" data-footnotes>\n<ol>\n<li id=\"fn-x\">\n<p>x says y<sup class=\"footnote-ref\"><a href=\"#fn-y\" id=\"fnref-y-2\" data-footnote-ref>2</a></sup>. <a href=\"#fnref-x\" class=\"footnote-backref\" data-footnote-backref data-footnote-backref-idx=\"1\" aria-label=\"Back to reference 1\">↩</a> <a href=\"#fnref-x-2\" class=\"footnote-backref\" data-footnote-backref data-footnote-backref-idx=\"1-2\" aria-label=\"Back to reference 1-2\">↩<sup class=\"footnote-ref\">2</sup></a></p>\n</li>\n<li id=\"fn-y\">\n<p>y says x<sup class=\"footnote-ref\"><a href=\"#fn-x\" id=\"fnref-x-2\" data-footnote-ref>1</a></sup>. <a href=\"#fnref-y\" class=\"footnote-backref\" data-footnote-backref data-footnote-backref-idx=\"2\" aria-label=\"Back to reference 2\">↩</a> <a href=\"#fnref-y-2\" class=\"footnote-backref\" data-footnote-backref data-footnote-backref-idx=\"2-2\" aria-label=\"Back to reference 2-2\">↩<sup class=\"footnote-ref\">2</sup></a></p>\n</li>\n</ol>\n</section>\n"),
        ("   [^ind3]: three space def.\n\nRef[^ind3]", "<p>Ref<sup class=\"footnote-ref\"><a href=\"#fn-ind3\" id=\"fnref-ind3\" data-footnote-ref>1</a></sup></p>\n<section class=\"footnotes\" data-footnotes>\n<ol>\n<li id=\"fn-ind3\">\n<p>three space def. <a href=\"#fnref-ind3\" class=\"footnote-backref\" data-footnote-backref data-footnote-backref-idx=\"1\" aria-label=\"Back to reference 1\">↩</a></p>\n</li>\n</ol>\n</section>\n"),
        ("Case test [^AbC] and [^abc].\n\n[^AbC]: one case.", "<p>Case test <sup class=\"footnote-ref\"><a href=\"#fn-AbC\" id=\"fnref-AbC\" data-footnote-ref>1</a></sup> and <sup class=\"footnote-ref\"><a href=\"#fn-AbC\" id=\"fnref-AbC-2\" data-footnote-ref>1</a></sup>.</p>\n<section class=\"footnotes\" data-footnotes>\n<ol>\n<li id=\"fn-AbC\">\n<p>one case. <a href=\"#fnref-AbC\" class=\"footnote-backref\" data-footnote-backref data-footnote-backref-idx=\"1\" aria-label=\"Back to reference 1\">↩</a> <a href=\"#fnref-AbC-2\" class=\"footnote-backref\" data-footnote-backref data-footnote-backref-idx=\"1-2\" aria-label=\"Back to reference 1-2\">↩<sup class=\"footnote-ref\">2</sup></a></p>\n</li>\n</ol>\n</section>\n"),
        ("Ref [^a&b] and [^q\"t] and [^<lt].\n\n[^a&b]: amp.\n[^q\"t]: quote.\n[^<lt]: lt.", "<p>Ref <sup class=\"footnote-ref\"><a href=\"#fn-a&amp;b\" id=\"fnref-a&amp;b\" data-footnote-ref>1</a></sup> and <sup class=\"footnote-ref\"><a href=\"#fn-q%22t\" id=\"fnref-q%22t\" data-footnote-ref>2</a></sup> and <sup class=\"footnote-ref\"><a href=\"#fn-%3Clt\" id=\"fnref-%3Clt\" data-footnote-ref>3</a></sup>.</p>\n<section class=\"footnotes\" data-footnotes>\n<ol>\n<li id=\"fn-a&amp;b\">\n<p>amp. <a href=\"#fnref-a&amp;b\" class=\"footnote-backref\" data-footnote-backref data-footnote-backref-idx=\"1\" aria-label=\"Back to reference 1\">↩</a></p>\n</li>\n<li id=\"fn-q%22t\">\n<p>quote. <a href=\"#fnref-q%22t\" class=\"footnote-backref\" data-footnote-backref data-footnote-backref-idx=\"2\" aria-label=\"Back to reference 2\">↩</a></p>\n</li>\n<li id=\"fn-%3Clt\">\n<p>lt. <a href=\"#fnref-%3Clt\" class=\"footnote-backref\" data-footnote-backref data-footnote-backref-idx=\"3\" aria-label=\"Back to reference 3\">↩</a></p>\n</li>\n</ol>\n</section>\n"),
        ("![img[^long]alt](i.png) and [text [^long] more](u)\n\n[^long]: note.", "<p><img src=\"i.png\" alt=\"imgalt\" /> and <a href=\"u\">text <sup class=\"footnote-ref\"><a href=\"#fn-long\" id=\"fnref-long-2\" data-footnote-ref>1</a></sup> more</a></p>\n<section class=\"footnotes\" data-footnotes>\n<ol>\n<li id=\"fn-long\">\n<p>note. <a href=\"#fnref-long\" class=\"footnote-backref\" data-footnote-backref data-footnote-backref-idx=\"1\" aria-label=\"Back to reference 1\">↩</a> <a href=\"#fnref-long-2\" class=\"footnote-backref\" data-footnote-backref data-footnote-backref-idx=\"1-2\" aria-label=\"Back to reference 1-2\">↩<sup class=\"footnote-ref\">2</sup></a></p>\n</li>\n</ol>\n</section>\n"),
        ("- item with def in list\n  [^lin]: def in list item.\n\nRef [^lin]", "<ul>\n<li>item with def in list</li>\n</ul>\n<p>Ref <sup class=\"footnote-ref\"><a href=\"#fn-lin\" id=\"fnref-lin\" data-footnote-ref>1</a></sup></p>\n<section class=\"footnotes\" data-footnotes>\n<ol>\n<li id=\"fn-lin\">\n<p>def in list item. <a href=\"#fnref-lin\" class=\"footnote-backref\" data-footnote-backref data-footnote-backref-idx=\"1\" aria-label=\"Back to reference 1\">↩</a></p>\n</li>\n</ol>\n</section>\n"),
        ("Nested label [^a[^b]] test.\n\n[^b]: nested.", "<p>Nested label [^a[^b]] test.</p>\n"),
        ("[^esc\\]a]: def.\n\nRef [^esc\\]a]", "<p>Ref <a href=\"def.\">^esc]a</a></p>\n"),
        ("Unused body[^ub] and target[^tg].\n\n[^ub]: unused says see [^tg] here.\n\n[^tg]: target note.", "<p>Unused body<sup class=\"footnote-ref\"><a href=\"#fn-ub\" id=\"fnref-ub\" data-footnote-ref>1</a></sup> and target<sup class=\"footnote-ref\"><a href=\"#fn-tg\" id=\"fnref-tg\" data-footnote-ref>2</a></sup>.</p>\n<section class=\"footnotes\" data-footnotes>\n<ol>\n<li id=\"fn-ub\">\n<p>unused says see <sup class=\"footnote-ref\"><a href=\"#fn-tg\" id=\"fnref-tg-2\" data-footnote-ref>2</a></sup> here. <a href=\"#fnref-ub\" class=\"footnote-backref\" data-footnote-backref data-footnote-backref-idx=\"1\" aria-label=\"Back to reference 1\">↩</a></p>\n</li>\n<li id=\"fn-tg\">\n<p>target note. <a href=\"#fnref-tg\" class=\"footnote-backref\" data-footnote-backref data-footnote-backref-idx=\"2\" aria-label=\"Back to reference 2\">↩</a> <a href=\"#fnref-tg-2\" class=\"footnote-backref\" data-footnote-backref data-footnote-backref-idx=\"2-2\" aria-label=\"Back to reference 2-2\">↩<sup class=\"footnote-ref\">2</sup></a></p>\n</li>\n</ol>\n</section>\n"),
        ("[^deep]: start\n\n        eight spaces = code?\n\nRef [^deep]", "<p>Ref <sup class=\"footnote-ref\"><a href=\"#fn-deep\" id=\"fnref-deep\" data-footnote-ref>1</a></sup></p>\n<section class=\"footnotes\" data-footnotes>\n<ol>\n<li id=\"fn-deep\">\n<p>start</p>\n<pre><code>eight spaces = code?\n</code></pre>\n<a href=\"#fnref-deep\" class=\"footnote-backref\" data-footnote-backref data-footnote-backref-idx=\"1\" aria-label=\"Back to reference 1\">↩</a>\n</li>\n</ol>\n</section>\n"),
        ("[^]:f", ""),
        ("> t\n[^a]:\n\nRef[^a]", "<blockquote>\n<p>t</p>\n</blockquote>\n<p>Ref<sup class=\"footnote-ref\"><a href=\"#fn-a\" id=\"fnref-a\" data-footnote-ref>1</a></sup></p>\n<section class=\"footnotes\" data-footnotes>\n<ol>\n<li id=\"fn-a\">\n<a href=\"#fnref-a\" class=\"footnote-backref\" data-footnote-backref data-footnote-backref-idx=\"1\" aria-label=\"Back to reference 1\">↩</a>\n</li>\n</ol>\n</section>\n"),
        ("[^yyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyy]: def\n\nRef [^yyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyy]\n", "<p>Ref <sup class=\"footnote-ref\"><a href=\"#fn-yyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyy\" id=\"fnref-yyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyy\" data-footnote-ref>1</a></sup></p>\n<section class=\"footnotes\" data-footnotes>\n<ol>\n<li id=\"fn-yyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyy\">\n<p>def <a href=\"#fnref-yyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyy\" class=\"footnote-backref\" data-footnote-backref data-footnote-backref-idx=\"1\" aria-label=\"Back to reference 1\">↩</a></p>\n</li>\n</ol>\n</section>\n"),
        ("[^yyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyy]: def\n\nRef [^yyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyy]\n", "<p>Ref [^yyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyy]</p>\n"),
        ("[^yyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyy]: def\nRef [^yyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyyy]\n", ""),
    ];
    for (src, want) in cases {
        assert_eq!(&to_html_opt(src, &Options { footnotes: true, ..Default::default() }), want, "input {src:?}");
    }
}

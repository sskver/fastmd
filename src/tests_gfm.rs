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
fn tables_are_off_by_default() {
    assert_eq!(to_html("|a|\n|-|\n|b|"), "<p>|a|\n|-|\n|b|</p>\n");
}

#[test]
fn lazy_lines_that_look_like_underlines_stay_paragraph_text() {
    // cmark 0.31.2 output; found by fuzzing the table rules against cmark-gfm
    let cases: &[(&str, &str)] = &[
        ("- f\n--\n  > q", "<ul>\n<li>f\n--\n<blockquote>\n<p>q</p>\n</blockquote>\n</li>\n</ul>\n"),
        ("- b\n  --\ni", "<ul>\n<li>\n<h2>b</h2>\n</li>\n</ul>\n<p>i</p>\n"),
        ("> b\n> --\ni", "<blockquote>\n<h2>b</h2>\n</blockquote>\n<p>i</p>\n"),
        ("-  a\n  - b", "<ul>\n<li>a</li>\n<li>b</li>\n</ul>\n"),
    ];
    for (src, want) in cases {
        assert_eq!(&to_html(src), want, "input {src:?}");
    }
}

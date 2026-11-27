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
fn tables_are_off_by_default() {
    assert_eq!(to_html("|a|\n|-|\n|b|"), "<p>|a|\n|-|\n|b|</p>\n");
}

#[test]
fn plain_list_and_setext_fixes_found_by_fuzzing_the_extensions() {
    // cmark 0.31.2 output; found by fuzzing the extensions against cmark-gfm
    let cases: &[(&str, &str)] = &[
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

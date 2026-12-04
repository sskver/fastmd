//! HTML safety: content that arrives from markdown syntax (destinations,
//! titles, alt text, code, plain text) must never be able to break out of
//! the generated markup. Author-written raw HTML is passed through and is
//! explicitly trusted - this is cmark's `--unsafe` policy, not cmark's
//! default (which omits raw HTML and blanks javascript:/data: hrefs); that
//! mode is `Options::safe`, covered in `src/tests_gfm.rs`.

use fastmd::to_html;

#[track_caller]
fn check(md: &str, want: &str) {
    assert_eq!(to_html(md).trim(), want.trim());
}

#[test]
fn plain_text_escaped_when_not_a_tag() {
    // a bare < that is not a valid tag start stays escaped
    check("a < b & c > d", "<p>a &lt; b &amp; c &gt; d</p>");
    check("3 < 5", "<p>3 &lt; 5</p>");
}

#[test]
fn code_never_executes() {
    check(
        "`<script>alert(1)</script>`",
        "<p><code>&lt;script&gt;alert(1)&lt;/script&gt;</code></p>",
    );
    check(
        "```\n</code></pre><script>x</script>\n```",
        "<pre><code>&lt;/code&gt;&lt;/pre&gt;&lt;script&gt;x&lt;/script&gt;\n</code></pre>",
    );
    check(
        "    </pre><img src=x onerror=alert(1)>",
        "<pre><code>&lt;/pre&gt;&lt;img src=x onerror=alert(1)&gt;\n</code></pre>",
    );
}

#[test]
fn link_destination_cannot_break_out() {
    // quotes in a destination must be percent-encoded, not emitted raw
    check(
        "[a](b\"onerror=\"c)",
        "<p><a href=\"b%22onerror=%22c\">a</a></p>",
    );
    check(
        "[a](<x\"y>)",
        "<p><a href=\"x%22y\">a</a></p>",
    );
    // closing the attribute + tag then injecting is impossible
    let out = to_html("[a](foo\"/>)<script>1</script>)");
    assert!(!out.contains("\"/><script>"), "breakout in {out}");
}

#[test]
fn link_title_cannot_break_out() {
    check(
        "[a](u \"t\\\"x\")",
        "<p><a href=\"u\" title=\"t&quot;x\">a</a></p>",
    );
    // an escaped quote inside a title comes back escaped, never raw
    let out = to_html("[a](u \"x\\\"y\")");
    assert!(out.contains("title=\"x&quot;y\""), "{out}");
    // unterminated title -> not a link at all, renders as literal text
    let out = to_html("[a](u \"x\\\" onmouseover=\\\"y\\\")");
    assert!(!out.contains("<a "), "should not be a link: {out}");
}

#[test]
fn image_alt_and_src_cannot_break_out() {
    check(
        "![a\"b](x)",
        "<p><img src=\"x\" alt=\"a&quot;b\" /></p>",
    );
    check(
        "![a](x\"y\"z)",
        "<p><img src=\"x%22y%22z\" alt=\"a\" /></p>",
    );
    // raw HTML inside alt is escaped into the attribute, not dropped
    // (cmark 0.31.2 render_plain behavior; it can never close the alt)
    check(
        "![<b>x</b>](i.png)",
        "<p><img src=\"i.png\" alt=\"&lt;b&gt;x&lt;/b&gt;\" /></p>",
    );
    let out = to_html(r#"![<x y='"onerror=alert(1) z">](i.png)"#);
    assert!(!out.contains("onerror=\"alert"), "raw quote in alt: {out}");
    assert!(out.starts_with("<p><img src=\"i.png\" alt=\"&lt;x"), "{out}");
}

#[test]
fn autolink_escaped() {
    // cmark allows a quote inside a URI autolink, but the href must
    // percent-encode it so it can never close the attribute
    let out = to_html("<http://x/\"y>");
    assert!(out.contains("href=\"http://x/%22y\""), "quote not encoded: {out}");
    assert!(!out.contains("/\"y\""), "raw quote in href: {out}");
    // an email autolink rejects the quote: renders as literal text
    let out = to_html("<a\"b@c.d>");
    assert!(!out.contains("<a href"), "should not autolink: {out}");
    // a normal autolink still works
    let out = to_html("<http://example.com/a_b>");
    assert!(out.contains("href=\"http://example.com/a_b\""), "{out}");
}

#[test]
fn entities_decode_but_stay_escaped() {
    // &lt; decodes to text, so it must be re-escaped on output:
    // it can never become a live tag
    check("&lt;script&gt;alert(1)&lt;/script&gt;", "<p>&lt;script&gt;alert(1)&lt;/script&gt;</p>");
    check("&amp;", "<p>&amp;</p>");
    check("&#60;b&#62;", "<p>&lt;b&gt;</p>");
    // non-special entities decode to real characters
    check("&copy;", "<p>©</p>");
    check("&#8212;", "<p>—</p>");
}

#[test]
fn reference_link_destinations_are_safe_too() {
    check(
        "[a][r]\n\n[r]: b\"c",
        "<p><a href=\"b%22c\">a</a></p>",
    );
}

#[test]
fn ampersands_in_destinations_are_escaped() {
    // a bare & must come back as &amp; in every href/src, like cmark:
    // uniform across links, images, autolinks and reference definitions
    check("[a](?x=1&y=2)", "<p><a href=\"?x=1&amp;y=2\">a</a></p>");
    check("![i](a?b=1&c=2)", "<p><img src=\"a?b=1&amp;c=2\" alt=\"i\" /></p>");
    check(
        "<http://x/?a&b>",
        "<p><a href=\"http://x/?a&amp;b\">http://x/?a&amp;b</a></p>",
    );
    check(
        "[a][r]\n\n[r]: /u?x=1&y=2",
        "<p><a href=\"/u?x=1&amp;y=2\">a</a></p>",
    );
    // a character reference in a destination decodes, then the result is
    // re-escaped only if it needs it (cmark agrees exactly)
    check(
        "[c](javascript&colon;alert(1))",
        "<p><a href=\"javascript:alert(1)\">c</a></p>",
    );
}

#[test]
fn javascript_urls_pass_through_by_policy() {
    // we do not filter url schemes (cmark only does so in its default safe
    // mode; --unsafe passes them through like us); a document that mixes
    // untrusted links with a browser is not a static-site build
    check(
        "[a](javascript:alert(1))",
        "<p><a href=\"javascript:alert(1)\">a</a></p>",
    );
}

#[test]
fn raw_html_is_trusted_and_passed_through() {
    // inline raw tags pass through inside their paragraph...
    check("<b>bold</b>", "<p><b>bold</b></p>");
    // ...and a lone tag on its own line is an HTML block, passed through raw
    check("<img src=x onerror=alert(1)>", "<img src=x onerror=alert(1)>");
}

#[test]
fn no_unbalanced_tags_on_typical_doc() {
    // smoke: every open tag we generate has a close (crude well-formedness
    // check on our own output, ignoring raw html and void elements)
    let md = "# h\n\npara **b** `c` [l](u)\n\n- a\n- b\n\n> q\n\n```x\ncode\n```\n";
    let out = to_html(md);
    let opens = out.matches("<p>").count();
    let closes = out.matches("</p>").count();
    assert_eq!(opens, closes, "unbalanced <p> in {out}");
    let o = out.matches("<ul>").count();
    let c = out.matches("</ul>").count();
    assert_eq!(o, c, "unbalanced <ul> in {out}");
    let o = out.matches("<pre>").count();
    let c = out.matches("</pre>").count();
    assert_eq!(o, c, "unbalanced <pre> in {out}");
}

/// cmark 0.31.2: a link label of 1000 bytes resolves, one of 1001 does not
#[test]
fn definition_labels_are_capped_at_1000_bytes() {
    for (n, linked) in [(999, true), (1000, true), (1001, false), (1500, false)] {
        let l = "a".repeat(n);
        let out = to_html(&format!("[{l}]: /u\n\n[{l}]\n"));
        assert_eq!(out.contains("<a href=\"/u\">"), linked, "label of {n} bytes: {out:.80}");
    }
}

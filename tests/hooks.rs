//! the hooks prototype: no hooks wanted is the plain converter, and a hook changes only its point

#![cfg(feature = "hooks")]

use fastmd::hooks::{to_html_with, Hooks, CODE, HEADING, LINK};
use fastmd::{to_html_opt, Options};

struct Nothing;
impl Hooks for Nothing {
    fn wants(&self) -> u8 {
        0
    }
}

/// asks for every point and changes nothing: the arguments must still reproduce the default
struct Everything;
impl Hooks for Everything {
    fn heading_attrs(&mut self, _: u8, _: &str) -> Option<String> {
        None
    }
}

struct Job;
impl Hooks for Job {
    fn wants(&self) -> u8 {
        HEADING | LINK | CODE
    }
    fn heading_attrs(&mut self, level: u8, inner: &str) -> Option<String> {
        Some(format!(" id=\"h{level}-{}\"", inner.len()))
    }
    fn link_dest(&mut self, dest: &mut String) {
        if dest.starts_with('/') {
            dest.insert_str(0, "/blog");
        }
    }
    fn code_block(&mut self, info: &str, code: &str, out: &mut String) -> bool {
        if info == "raw" {
            out.push_str(&format!("<pre class=\"raw\">{}</pre>\n", code.trim_end()));
            true
        } else {
            false
        }
    }
}

fn corpora() -> Vec<String> {
    ["corpus/readme.md", "corpus/posts.md", "corpus/spec-0.31.2.txt"].iter().map(|f| std::fs::read_to_string(f).unwrap()).collect()
}

#[test]
fn unused_hooks_change_nothing() {
    let opt = Options::default();
    for src in corpora() {
        assert_eq!(to_html_with(&src, &opt, &mut Nothing), to_html_opt(&src, &opt));
    }
}

#[test]
fn hooks_that_decline_reproduce_the_default() {
    let opt = Options::default();
    for src in corpora() {
        // `Everything` wants all three points and declines at each: heading_attrs None still
        // writes the tag through the hook path, code_block false falls through
        assert_eq!(to_html_with(&src, &opt, &mut Everything), to_html_opt(&src, &opt));
    }
}

#[test]
fn each_hook_changes_its_point() {
    let md = "# Title *x*\n\nsee [a](/p) and ![i](/q.png)\n\n```raw\n<b>\n```\n\n```rust\nfn main() {}\n```\n";
    let html = to_html_with(md, &Options::default(), &mut Job);
    assert_eq!(
        html,
        "<h1 id=\"h1-16\">Title <em>x</em></h1>\n<p>see <a href=\"/blog/p\">a</a> and <img src=\"/blog/q.png\" alt=\"i\" /></p>\n<pre class=\"raw\"><b></pre>\n<pre><code class=\"language-rust\">fn main() {}\n</code></pre>\n"
    );
}

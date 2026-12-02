//! the jobs the hooks are for, in one hook set, run over markdown files:
//!
//!   cargo run --release --features hooks --example hooks_blog -- post.md > post.html
//!
//! 1. heading ids and anchor links, and a table of contents collected on the way
//! 2. external links open in a new tab, relative links get a prefix
//! 3. code blocks wrapped in a div that carries the language, and one language highlighted by hand
//! 4. images load lazily, and a titled image becomes a figure with a caption
//! 5. raw html filtered: a `<script>` block is dropped, `<kbd>` and `<br>` are kept, the rest passes
//! 6. tables wrapped so they scroll instead of breaking the layout

use fastmd::hooks::{to_html_with, CodeBlock, Handled, Heading, Hooks, Image, Link, Out, Wants, Wrap};
use fastmd::Options;
use std::collections::HashMap;

#[derive(Default)]
struct Blog {
    /// the table of contents: level, id, text
    toc: Vec<(u8, String, String)>,
    seen: HashMap<String, u32>,
    /// links that were rewritten or marked, for the report
    external: u32,
}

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

impl Hooks for Blog {
    // the default is every point, which is the safe thing. a hook set that knows what it uses can
    // say so and the writer skips the preparation for the rest; here all six are used

    fn heading(&mut self, h: &mut Heading<'_>) {
        // 1. ids, with a counter for repeated headings
        let base = slug(h.text());
        let n = self.seen.entry(base.clone()).or_insert(0);
        let id = if *n == 0 { base.clone() } else { format!("{base}-{n}") };
        *n += 1;
        self.toc.push((h.level(), id.clone(), h.text().to_string()));
        h.set_id(id.clone());
        h.after(format!(" <a class=\"anchor\" href=\"#{id}\" aria-label=\"link to this section\">#</a>"));
    }

    fn link(&mut self, l: &mut Link<'_>) {
        // 2. external links open in a new tab, root-relative ones are moved under /blog
        let dest = l.dest().to_string();
        if dest.starts_with("http://") || dest.starts_with("https://") {
            l.attr("rel", "noopener noreferrer");
            l.attr("target", "_blank");
            self.external += 1;
        } else if dest.starts_with('/') {
            l.set_dest(format!("/blog{dest}"));
        }
    }

    fn image(&mut self, i: &mut Image<'_>) {
        // 4. lazy loading, and a figure for an image with a title
        i.attr("loading", "lazy");
        i.attr("decoding", "async");
        if let Some(caption) = i.title().map(str::to_string) {
            i.remove_title();
            let mut cap = String::new();
            for c in caption.chars() {
                match c {
                    '&' => cap.push_str("&amp;"),
                    '<' => cap.push_str("&lt;"),
                    '>' => cap.push_str("&gt;"),
                    c => cap.push(c),
                }
            }
            i.wrap("<figure>", format!("<figcaption>{cap}</figcaption></figure>"));
        }
    }

    fn table(&mut self, t: &mut Wrap) {
        // 6. a scrolling wrapper
        t.before("<div class=\"table-scroll\">");
        t.after("</div>\n");
    }

    fn code_block(&mut self, c: &mut CodeBlock<'_>, out: &mut Out<'_>) -> Handled {
        // 3. one language is highlighted by hand (a stand-in for a real highlighter), the rest are
        // wrapped around the default output
        let lang = c.lang().to_string();
        if lang == "toy" {
            let code = c.code().to_string();
            out.push_html("<pre class=\"hl\"><code>");
            for line in code.lines() {
                match line.split_once('#') {
                    Some((code, comment)) => {
                        out.push_text(code);
                        out.push_html("<span class=\"comment\">#");
                        out.push_text(comment);
                        out.push_html("</span>\n");
                    }
                    None => {
                        out.push_text(line);
                        out.push_html("\n");
                    }
                }
            }
            out.push_html("</code></pre>\n");
            return Handled::Yes;
        }
        let default = c.default_html().to_string();
        out.push_html(&format!("<div class=\"code\" data-lang=\"{}\">", if lang.is_empty() { "text" } else { &lang }));
        out.push_html(&default);
        out.push_html("</div>\n");
        Handled::Yes
    }

    fn html_block(&mut self, raw: &str, out: &mut Out<'_>) -> Handled {
        // 5. a `<script>` block means nothing in plain html output: drop it. everything else passes
        if raw.trim_start().starts_with("<script") {
            out.push_html("");
            return Handled::Yes;
        }
        Handled::No
    }

    fn html_inline(&mut self, raw: &str, out: &mut Out<'_>) -> Handled {
        // 5. keep a few tags, drop the rest of the inline html
        let tag = raw.trim_start_matches('<').trim_start_matches('/').split(|c: char| !c.is_ascii_alphanumeric()).next().unwrap_or("");
        if matches!(tag, "kbd" | "br" | "sub" | "sup") {
            out.push_html(raw);
        }
        Handled::Yes
    }

    fn wants(&self) -> Wants {
        Wants::ALL
    }
}

fn main() {
    let paths: Vec<String> = std::env::args().skip(1).collect();
    if paths.is_empty() {
        eprintln!("usage: hooks_blog post.md [more.md ...]");
        std::process::exit(2);
    }
    let opt = Options { front_matter: true, tables: true, tasklists: true, footnotes: true, autolinks: true, single_tilde: true, ..Default::default() };
    for path in paths {
        let src = std::fs::read_to_string(&path).unwrap_or_else(|e| {
            eprintln!("{path}: {e}");
            std::process::exit(1);
        });
        let mut blog = Blog::default();
        let html = to_html_with(&src, &opt, &mut blog);
        println!("<!-- {path} -->");
        if !blog.toc.is_empty() {
            println!("<nav class=\"toc\"><ul>");
            for (level, id, text) in &blog.toc {
                let pad = "  ".repeat(*level as usize - 1);
                println!("{pad}<li><a href=\"#{id}\">{}</a></li>", fastmd::escape_html(text));
            }
            println!("</ul></nav>");
        }
        print!("{html}");
        eprintln!("{path}: {} headings, {} external links", blog.toc.len(), blog.external);
    }
}

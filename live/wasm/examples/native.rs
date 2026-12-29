//! the native fastmd for the comparison in live/test/compare.mjs. stdin is a row of
//! `flags length\n` and that many bytes of markdown, stdout a row of `length\n` and the html.
//! the flags are those of `render` in src/lib.rs

use std::io::{Read, Write};

fn main() -> std::io::Result<()> {
    let mut input = Vec::new();
    std::io::stdin().read_to_end(&mut input)?;
    let mut out = Vec::new();
    let mut rest = &input[..];
    while let Some(eol) = rest.iter().position(|&b| b == b'\n') {
        let head = std::str::from_utf8(&rest[..eol]).expect("a header line");
        let (flags, len) = head.split_once(' ').expect("flags and length");
        let (flags, len): (u32, usize) = (flags.parse().expect("flags"), len.parse().expect("length"));
        let text = String::from_utf8_lossy(&rest[eol + 1..eol + 1 + len]);
        rest = &rest[eol + 1 + len..];
        let html = fastmd::to_html_opt(
            &text,
            &fastmd::Options {
                tables: flags & 1 != 0,
                tasklists: flags & 2 != 0,
                footnotes: flags & 4 != 0,
                autolinks: flags & 8 != 0,
                single_tilde: flags & 16 != 0,
                safe: flags & 32 != 0,
                front_matter: flags & 64 != 0,
            },
        );
        writeln!(out, "{}", html.len())?;
        out.extend_from_slice(html.as_bytes());
    }
    std::io::stdout().write_all(&out)
}

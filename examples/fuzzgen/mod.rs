//! the document generators the differential fuzz examples share, so
//! `fuzzout` (build vs build) and `fuzzcm` (build vs cmark) see exactly the
//! same inputs. a deterministic splitmix-style step hands out indices; the
//! caller owns the state.
//!
//! modes: 0 = random characters, 1 = emphasis soup, 2 = inline + raw HTML
//! tokens, 3 = list/definition blocks, 4 = nested image/link chains,
//! 5 = bracket and paren soup

pub fn gen(mode: usize, r: &mut impl FnMut(usize) -> usize) -> String {
    match mode {
        0 => {
            let alpha = b"*_~[]()<>`\\#!?\"'&;: \n\t-abz.\x01/\xFF";
            let n = 1 + r(alpha.len() * 3);
            let mut s = String::new();
            for _ in 0..n {
                s.push(alpha[r(alpha.len())] as char);
            }
            s
        }
        1 => {
            // emphasis soup: runs of the three markers around short words
            let tok: [&str; 12] = [
                "*", "**", "***", "_", "__", "~~", "a", "b ", " c", "\\", "\\*", " ",
            ];
            let n = 2 + r(40);
            let mut s = String::new();
            for _ in 0..n {
                s.push_str(tok[r(tok.len())]);
            }
            s
        }
        2 => {
            // inline + raw HTML tokens, construct-sized
            let tok: [&str; 14] = [
                "<!--", "-->", "<![CDATA[", "]]>", "<?", "?>", "<!X ", "<b>", "</b>",
                "a ", "\n", "![*a](u)*", "*__", "<!---->",
            ];
            let n = 1 + r(16);
            let mut s = String::new();
            for _ in 0..n {
                s.push_str(tok[r(tok.len())]);
            }
            s
        }
        3 => {
            // block structure: markers, blank lines, definitions, html blocks
            let line: [&str; 14] = [
                "- ", "1. ", "> ", "  ", "\t", "[d]: /u\n", "[d]", "[e]", "a", "<!-- x -->",
                "<div>", "```", "    code", "\n",
            ];
            let n = 1 + r(12);
            let mut s = String::new();
            for _ in 0..n {
                let l = line[r(line.len())];
                s.push_str(l);
                if !l.ends_with('\n') && r(3) == 0 {
                    s.push('\n');
                }
            }
            s
        }
        4 => {
            // short nested image/link chains
            let n = 1 + r(30);
            let mut s = String::new();
            for _ in 0..n {
                match r(4) {
                    0 => s.push_str("!["),
                    1 => s.push('['),
                    2 => s.push_str("](u)"),
                    _ => s.push('a'),
                }
            }
            s
        }
        _ => {
            let n = 1 + r(40);
            let mut s = String::new();
            for _ in 0..n {
                match r(6) {
                    0 => s.push_str("[]("),
                    1 => s.push('('),
                    2 => s.push(')'),
                    3 => s.push_str("\\("),
                    4 => s.push_str("](u)"),
                    _ => s.push('['),
                }
            }
            s
        }
    }
}

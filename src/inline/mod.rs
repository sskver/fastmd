//! inline span parsing with the CommonMark delimiter-stack algorithm:
//! scan into a node list, resolve emphasis by matching openers/closers,
//! then emit straight into the output buffer.

mod simd;
pub(crate) mod sse;
mod output;
mod nodes;
mod punct_table;
mod delim;
mod scan;
mod links;
mod emit;
mod hookpoints;
#[cfg(feature = "events")]
mod events;

use super::entities::try_entity;
use super::{autolink, html, refs, Converter, Esc};

pub(crate) use simd::*;
pub(crate) use output::*;
pub(crate) use nodes::*;
pub(crate) use delim::*;
pub(crate) use links::*;
pub(crate) use hookpoints::push_decoded;
#[cfg(any(feature = "events", feature = "hooks"))]
use scan::is_plain;

const ESC_INLINE: Esc = Esc::Entities; // paragraph text: content again
const ESC_TITLE: Esc = Esc::Entities; // titles decode references too

/// Escape `&`, `<`, `>` and `"` (cmark escapes quotes in text
/// as well, so the result is safe in both text and attribute contexts).
pub fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    escape_html_to(s.as_bytes(), &mut out, Esc::Raw);
    out
}

#[cfg(test)]
mod simd_tests {
    use super::{find_long, find_text, simd_find, simd_find_not, simd_find_stop, simd_mask32};

    // the simd scanners are checked against the obvious byte loop at every
    // length and offset around the 16-byte block edges

    #[test]
    fn url_raw_table_is_the_url_safe_set_without_ampersand() {
        for b in 0..=255u8 {
            assert_eq!(super::URL_RAW[b as usize], super::is_url_safe(b) && b != b'&', "byte {b}");
        }
    }

    #[test]
    fn push_run_copies_every_length_and_keeps_what_was_there() {
        for len in 0..=70usize {
            let src: Vec<u8> = (0..len).map(|k| b'a' + (k % 26) as u8).collect();
            for pre in [0usize, 1, 5, 33] {
                let mut out = "x".repeat(pre);
                super::push_run(&mut out, &src);
                super::push_run(&mut out, &src[..len / 2]);
                let want = format!("{}{}{}", "x".repeat(pre), String::from_utf8_lossy(&src), String::from_utf8_lossy(&src[..len / 2]));
                assert_eq!(out, want, "len {len} pre {pre}");
            }
        }
        // multibyte text split at ASCII stays valid
        let mut out = String::new();
        super::push_run(&mut out, "caf\u{e9} \u{4e16}\u{754c}".as_bytes());
        assert_eq!(out, "caf\u{e9} \u{4e16}\u{754c}");
    }

    #[test]
    fn simd_find_matches_the_byte_loop_at_every_boundary() {
        const SET: [u8; 3] = *b"*_<";
        for len in 0..=70usize {
            for hit in 0..=len {
                // hit == len means no needle at all
                let mut s = vec![b'a'; len];
                if hit < len {
                    s[hit] = SET[hit % 3];
                }
                // a hit before `from` must be ignored
                for from in 0..=len {
                    let want_find = (from..len).find(|&k| SET.contains(&s[k])).unwrap_or(len);
                    assert_eq!(simd_find(&s, from, SET), want_find, "find len {len} hit {hit} from {from}");
                    let want_not = (from..len).find(|&k| !SET.contains(&s[k])).unwrap_or(len);
                    assert_eq!(simd_find_not(&s, from, SET), want_not, "find_not len {len} hit {hit} from {from}");
                }
            }
        }
        // needles anywhere in the last partial block (or in both halves of the
        // overlapping loads of a short slice), several at once
        for len in 0..=48usize {
            for step in [2, 3, 5] {
                let s: Vec<u8> = (0..len).map(|k| if k % step == 0 { b'*' } else { b'x' }).collect();
                for from in 0..=len {
                    let want = (from..len).find(|&k| s[k] == b'*').unwrap_or(len);
                    assert_eq!(simd_find(&s, from, *b"*"), want, "len {len} step {step} from {from}");
                    let want_not = (from..len).find(|&k| s[k] != b'*').unwrap_or(len);
                    assert_eq!(simd_find_not(&s, from, *b"*"), want_not, "not len {len} step {step} from {from}");
                }
            }
        }
        // a NUL needle must not match the zeroed lanes a short load leaves unused
        for len in 0..=20usize {
            let s = vec![b'a'; len];
            for from in 0..=len {
                assert_eq!(simd_find(&s, from, [b'\r', 0]), len, "nul len {len} from {from}");
            }
        }
        // ...and for simd_find_not a NUL in the set must not hide the end of the slice
        for len in 0..=20usize {
            let s = vec![0u8; len];
            for from in 0..=len {
                assert_eq!(simd_find_not(&s, from, [0, b'x']), len, "not nul len {len} from {from}");
            }
        }
        // different needles in the head and the tail load of a short slice
        for len in 4..16usize {
            for a in 0..len {
                for b in a..len {
                    let mut s = vec![b'a'; len];
                    s[b] = SET[b % 3];
                    s[a] = SET[(a + 1) % 3];
                    for from in 0..=len {
                        let want = (from..len).find(|&k| SET.contains(&s[k])).unwrap_or(len);
                        assert_eq!(simd_find(&s, from, SET), want, "two len {len} at {a},{b} from {from}");
                    }
                }
            }
        }
    }

    #[test]
    fn is_plain_matches_the_byte_loop() {
        // the scan is the non-AVX2 fallback of find_text, so AVX2 runs never reach it
        // through the converter: check it directly against the rule it implements
        let alphabet = *b"a *`\n\t_\\";
        let want = |s: &[u8]| {
            s.iter().enumerate().all(|(k, &c)| {
                !super::scan::INLINE_SET.contains(&c) && !(c == b'\n' && k > 0 && matches!(s[k - 1], b' ' | b'\t'))
            })
        };
        // every string over the alphabet up to 5 bytes, and longer ones around the block edges
        let mut cases: Vec<Vec<u8>> = vec![vec![]];
        for _ in 0..5 {
            let next: Vec<Vec<u8>> = cases
                .iter()
                .filter(|c| c.len() == cases.last().unwrap().len())
                .flat_map(|c| alphabet.iter().map(move |&b| [c.as_slice(), &[b]].concat()))
                .collect();
            cases.extend(next);
        }
        for len in [15usize, 16, 17, 31, 32, 33, 40] {
            for k in 0..len {
                for tail in [&b" \n"[..], b"\t\n", b"a\n", b"\n", b"*"] {
                    let mut s = vec![b'a'; k];
                    s.extend_from_slice(tail);
                    s.resize(len.max(s.len()), b'a');
                    cases.push(s);
                }
            }
        }
        for s in &cases {
            assert_eq!(super::scan::is_plain(s), want(s), "{:?}", String::from_utf8_lossy(s));
        }
    }

    #[test]
    fn simd_find_stop_matches_the_byte_loop_at_every_boundary() {
        // stop bytes: the needle and control bytes; near-misses must NOT
        // stop, and they sit exactly on the edges of the signed-compare
        // trick (0x20/0x21 straddle the 0x20 test, 0x7f/0x80 straddle the
        // sign flip, 0xa0 flips to the compare threshold itself,
        // 0x3d/0x3f/0xbe are the needle plus and minus one, raw and flipped)
        const NEEDLE: u8 = b'>';
        for len in 0..=70usize {
            for hit in 0..=len {
                for c in [NEEDLE, 0x00, b'\n', 0x1f, 0x20, 0x21, 0x3d, 0x3f, 0x7f, 0x80, 0xa0, 0xbe, 0xff] {
                    // hit == len means no special byte at all
                    let mut s = vec![b'a'; len];
                    if hit < len {
                        s[hit] = c;
                    }
                    for from in 0..=len {
                        let want = (from..len)
                            .find(|&k| s[k] == NEEDLE || s[k] <= 0x20)
                            .unwrap_or(len);
                        assert_eq!(
                            simd_find_stop(&s, from, NEEDLE),
                            want,
                            "stop len {len} byte {c:#04x} hit {hit} from {from}"
                        );
                    }
                }
            }
        }
        // needle and control bytes interleaved in the last partial block,
        // which this scan has no overlapping tail load for
        for len in 16..=48usize {
            let s: Vec<u8> = (0..len)
                .map(|k| match k % 5 {
                    0 => NEEDLE,
                    3 => b'\n',
                    _ => b'x',
                })
                .collect();
            for from in 0..=len {
                let want = (from..len)
                    .find(|&k| s[k] == NEEDLE || s[k] <= 0x20)
                    .unwrap_or(len);
                assert_eq!(simd_find_stop(&s, from, NEEDLE), want, "mixed len {len} from {from}");
            }
        }
    }

    #[test]
    fn find_text_matches_the_byte_loop_at_every_boundary() {
        // the obvious answer: the first stop at or after `from`, and whether
        // one of `& " >` comes before it
        let want = |s: &[u8], from: usize, plain: bool| -> (usize, bool) {
            let mut esc = false;
            for k in from..s.len() {
                let stop = if plain {
                    super::scan::INLINE_SET.contains(&s[k]) || s[k] == b'\n' && k > 0 && matches!(s[k - 1], b' ' | b'\t')
                } else {
                    super::scan::SCAN_SET.contains(&s[k])
                };
                if stop {
                    return (k, esc);
                }
                esc |= matches!(s[k], b'&' | b'"' | b'>');
            }
            (s.len(), esc)
        };
        // every byte value somewhere, then the interesting ones at each spot
        let all: Vec<u8> = (0..=255u8).collect();
        for from in 0..all.len() {
            // plain scans always start at 0
            for plain in [false, from == 0] {
                if let Some(got) = if plain { find_text::<true>(&all, from) } else { find_text::<false>(&all, from) } {
                    assert_eq!(got, want(&all, from, plain), "all bytes from {from} plain {plain}");
                }
            }
        }
        let specials = [b'&', b'"', b'>', b'<', b'\n', b' ', b'\t', b'*', b'~', b'`', b'!', b'[', 0x80, b'.', b'.'];
        for len in 0..=70usize {
            for hit in 0..=len {
                for &c in &specials {
                    for &d in b"& a" {
                        // `d` sits before `c`: an escape before a stop, a space
                        // before a newline, or nothing special
                        let mut s = vec![b'a'; len];
                        if hit < len {
                            s[hit] = c;
                            if hit > 0 {
                                s[hit - 1] = d;
                            }
                        }
                        for from in 0..=len {
                            // plain scans always start at 0
                            for plain in [false, from == 0] {
                                let got = if plain { find_text::<true>(&s, from) } else { find_text::<false>(&s, from) };
                                if let Some(got) = got {
                                    assert_eq!(got, want(&s, from, plain), "len {len} hit {hit} c {c} d {d} from {from} plain {plain}");
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn find_long_matches_simd_find() {
        for len in 0..=200usize {
            for hit in 0..=len {
                let mut s = vec![b'a'; len];
                if hit < len {
                    s[hit] = if hit % 2 == 0 { b'\r' } else { 0 };
                }
                for from in (0..=len).step_by(7) {
                    assert_eq!(find_long(&s, from, [b'\r', 0]), simd_find(&s, from, [b'\r', 0]), "len {len} hit {hit} from {from}");
                }
            }
        }
    }

    #[test]
    fn mask32_matches_the_byte_loop() {
        // `<` or `&` at every pair of positions, over filler one bit away from a needle and a
        // non-ASCII byte, which a sloppy zero-byte test would report
        for len in 0..=40usize {
            for a in 0..=len {
                for b in a..=len {
                    let mut s: Vec<u8> = (0..len).map(|k| [b'=', 0xbc, b'\''][k % 3]).collect();
                    if a < len {
                        s[a] = b'<';
                    }
                    if b < len {
                        s[b] = b'&';
                    }
                    for i in 0..=len {
                        let want = s[i..].iter().take(32).enumerate().fold(0u32, |m, (k, c)| m | u32::from(b"&<>\"".contains(c)) << k);
                        assert_eq!(simd_mask32(&s, i, *b"&<>\""), want, "len {len} at {a},{b} from {i}");
                        assert_eq!(super::simd::mask32_portable(&s, i, *b"&<>\""), want, "portable len {len} at {a},{b} from {i}");
                    }
                }
            }
        }
    }

    #[test]
    fn escape_matches_a_byte_at_a_time_at_every_offset() {
        use super::{escape_html_to, try_entity, Esc};
        let naive = |s: &str, decode: bool| {
            let esc = |c: char| match c {
                '&' => "&amp;".to_string(),
                '<' => "&lt;".to_string(),
                '>' => "&gt;".to_string(),
                '"' => "&quot;".to_string(),
                c => c.to_string(),
            };
            let (mut out, mut i) = (String::new(), 0);
            while let Some(c) = s[i..].chars().next() {
                if decode && c == '&' {
                    if let Some((used, d)) = try_entity(&s.as_bytes()[i..]) {
                        out.extend(std::str::from_utf8(d.bytes()).unwrap().chars().map(esc));
                        i += used;
                        continue;
                    }
                }
                out += &esc(c);
                i += c.len_utf8();
            }
            out
        };
        // the long reference is wider than a block, so it ends past the one it starts in
        let parts = ["<", "&", "></p>", "\"&&\"", "&amp;", "&lt;<", "&nope;", "&#60;&#x3e;", "&CounterClockwiseContourIntegral;", "\u{e9}<\u{4e16}>"];
        for a in parts {
            for b in parts {
                for pre in [0usize, 1, 2, 14, 15, 16, 17, 29, 30, 31, 32, 33] {
                    for gap in [0usize, 1, 15, 16, 17, 32] {
                        for post in [0usize, 1, 16, 40] {
                            let s = format!("{}{a}{}{b}{}", "x".repeat(pre), "y".repeat(gap), "z".repeat(post));
                            for (mode, decode) in [(Esc::Raw, false), (Esc::Entities, true)] {
                                let mut out = String::from("kept");
                                escape_html_to(s.as_bytes(), &mut out, mode);
                                assert_eq!(out[4..], naive(&s, decode), "{s:?} decode {decode}");
                            }
                        }
                    }
                }
            }
        }
    }
}

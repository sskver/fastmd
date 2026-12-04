//! inline span parsing with the CommonMark delimiter-stack algorithm:
//! scan into a node list, resolve emphasis by matching openers/closers,
//! then emit straight into the output buffer.

mod simd;
mod output;
mod nodes;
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
use scan::*;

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
    use super::{simd_find, simd_find_not, simd_find_stop};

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
        // needles anywhere in the last partial block, several at once
        for len in 16..=48usize {
            let s: Vec<u8> = (0..len).map(|k| if k % 5 == 0 { b'*' } else { b'x' }).collect();
            for from in 0..=len {
                let want = (from..len).find(|&k| s[k] == b'*').unwrap_or(len);
                assert_eq!(simd_find(&s, from, *b"*"), want);
            }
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
}

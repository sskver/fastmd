//! delimiter runs: flanking rules and the emphasis matching algorithm

use super::punct_table::PUNCT;
use super::*;

pub(crate) fn is_ascii_punct(b: u8) -> bool {
    matches!(b, b'!'..=b'/' | b':'..=b'@' | b'['..=b'`' | b'{'..=b'~')
}

/// push the delimiter node for the `*`, `_` or `~` run `t[i..i + k]` (plus a
/// literal tilde when a `~` run has an odd length)
pub(super) fn push_delim_run(t: &[u8], out: &mut Vec<N>, i: usize, c: u8, k: usize, strict: bool) {
    // one-tilde mode: the tildes around an emphasis run do not count (see char_before_skip_tilde)
    let (lf, rf, punct_before, punct_after) = if strict && c == b'~' {
        let (l, r) = flank_with(char_before(t, i), char_after(t, i + k), p_punct);
        (l, r, false, false)
    } else if strict {
        let (b, a) = (char_before_skip_tilde(t, i), char_after_skip_tilde(t, i + k));
        let (l, r) = flank_chars(b, a);
        (l, r, b.is_some_and(|ch| c_punct(Some(ch))), a.is_some_and(|ch| c_punct(Some(ch))))
    } else {
        let (l, r) = flanking(t, i, i + k);
        (l, r, precedes_punct(t, i), follows_punct(t, i + k))
    };
    let (can_open, can_close) = if c == b'_' {
        (lf && (!rf || punct_before), rf && (!lf || punct_after))
    } else {
        (lf, rf)
    };
    // strikethrough pairs only: an odd run cannot open or close, and its last
    // tilde stays literal
    let pairs = c == b'~';
    let usable = !pairs || strict || k.is_multiple_of(2);
    let mut nd = N::new(Kind::Delim, i, i + k);
    nd.e = NO_NEXT; // open-match chain head
    nd.s = NO_NEXT; // outermost closer (set on match)
    nd.c = c;
    // one-tilde mode: a run of one or two tildes is a single unit either way, and the
    // flags say which
    nd.n = if pairs && strict { 1 } else if pairs { (k / 2) as u32 } else { k as u32 };
    if pairs && strict {
        nd.flags |= F_STRICT | if k == 1 { F_ONE } else { 0 };
    }
    nd.orig = k as u32;
    nd.set_open(can_open && usable);
    nd.set_close(can_close && usable);
    out.push(nd);
    if !usable {
        let mut lit = N::new(Kind::Esc, i + k - 1, i + k);
        lit.c = b'~';
        out.push(lit);
    }
}

// emphasis resolution (CommonMark "process emphasis")

/// emphasis class floors (commonmark.js openers_bottom): after a closer
/// fails, openers at or before it are dead for closers of the same class
pub(super) fn delim_class(nd: &N) -> usize {
    // six distinct buckets per delimiter char: (open|close) x (orig % 3)
    let base = if nd.c == b'_' {
        0
    } else if nd.c == b'*' {
        6
    } else {
        12
    };
    // cmark-gfm keeps one floor per length for tildes, whether the closer can open or not
    base + if nd.open() && nd.flags & F_STRICT == 0 { 3 } else { 0 } + (nd.orig % 3) as usize
}

/// resolve emphasis within nodes[lo..hi], appending matches (in match order) to
/// `ms`. no nodes move: openers and closers just lose characters from `n`, and
/// the wrapper tags live in the match list. link/image children form their own
/// ranges with their own opener stack, like cmark's per-container recursion.
/// one left-to-right pass settles the whole range, with no second pass over the
/// inside of a matched pair: a closer that already matched keeps its hop target,
/// so a later closer can only reach an opener outside the pairs to its left, and
/// an opener left inside a pair cannot pair with a closer outside it either
/// (that would cross), so the interior is settled when the pair is recorded
pub(super) fn process_emphasis(
    nodes: &mut [N],
    lo: usize,
    hi: usize,
    ms: &mut Vec<M>,
    depth: u32,
) {
    if depth >= crate::MAX_DEPTH {
        return; // deeper delimiters stay literal rather than overflow
    }
    let mut bottom = [-1isize; 18];
    let mut ci = lo;
    // link/image ranges this walk has passed, in increasing order: their
    // delimiters belong to the child, never to a closer outside, so the search
    // hops over them
    let mut spans: Vec<(u32, u32)> = Vec::new();
    // a closer with characters left matches again at once, and its next opener is left of the one it
    // just took: everything between them is settled. so its search resumes there, where starting
    // from the closer walked past every opener it had already matched, once per match, which made
    // one long closing run over n openers quadratic
    let mut resume_ci = usize::MAX;
    let mut resume_j = 0usize;
    while ci < hi {
        let ck = nodes[ci].k;
        if ck == Kind::Link || ck == Kind::Image {
            let ce = (nodes[ci].e as usize).min(hi);
            process_emphasis(nodes, ci + 1, ce, ms, depth + 1);
            spans.push((ci as u32, ce as u32));
            ci = ce;
            continue;
        }
        if ck != Kind::Delim || !nodes[ci].close() || nodes[ci].n == 0 {
            ci += 1;
            continue;
        }
        let c = nodes[ci].c;
        let cls = delim_class(&nodes[ci]);
        let floor = bottom[cls];
        let mut found = None;
        let mut j = if resume_ci == ci { resume_j } else { ci };
        // the child-range pointer restarts for every closer: `j` only moves
        // left within one search, so ranges behind it can be dropped as it
        // goes, but a pointer popped by this closer must not be there for the
        // next one - sharing them let a closer reach the delimiters inside a
        // child link and match across its boundary
        let mut si = spans.len();
        'search: while j > lo {
            j -= 1;
            if j as isize <= floor {
                break;
            }
            loop {
                // inside a child link/image range: hop to its opener node
                if si > 0 && spans[si - 1].0 as usize >= j {
                    // a search, not a step: after a hop over a long pair there can be any number
                    // of ranges to skip, and once per closer that was quadratic
                    si = spans[..si].partition_point(|s| (s.0 as usize) < j);
                }
                if si > 0 && j < spans[si - 1].1 as usize {
                    // land on the link node itself; openers before it are
                    // still reachable, so the class floor is not raised
                    j = spans[si - 1].0 as usize;
                    if (j as isize) <= floor {
                        break 'search;
                    }
                    continue;
                }
                let od = &nodes[j];
                if od.k == Kind::Delim
                    && od.open()
                    && od.c == c
                    && od.n != 0
                {
                    let odd_match = (nodes[ci].open() || od.close())
                        && !nodes[ci].orig.is_multiple_of(3)
                        && (od.orig + nodes[ci].orig).is_multiple_of(3);
                    if !odd_match {
                        found = Some(j);
                        break 'search;
                    }
                }
                // j is the closer of an already matched pair: everything
                // between it and its opener is captured, so hop to the
                // outermost opener and re-check there
                if od.k == Kind::Delim && od.flags & (F_SPAN | F_DROP) != 0 {
                    // s caches the outermost (smallest) opener matched;
                    // matches for one closer chain strictly leftward
                    let p = od.s as usize;
                    if p < j {
                        j = p;
                        // the hop jumps left, past whatever the outer loop
                        // would have stopped at, so the class floor must be
                        // re-checked here too: following these hops without it
                        // walks the whole chain of earlier pairs on every
                        // closer, quadratic on "***\\" * n
                        if (j as isize) <= floor {
                            break 'search;
                        }
                        continue;
                    }
                }
                break;
            }
        }
        let Some(oi) = found else {
            bottom[delim_class(&nodes[ci])] = ci as isize - 1;
            if !nodes[ci].open() {
                nodes[ci].set_close(false); // dead closer
            }
            ci += 1;
            continue;
        };
        // cmark-gfm: a strikethrough opener and closer of different lengths (`~` and `~~`) give
        // up, and every delimiter between them and both of them are dropped
        if c == b'~' && nodes[oi].flags & F_STRICT != 0 && nodes[oi].orig != nodes[ci].orig {
            let mut k = ci;
            loop {
                let nd = &mut nodes[k];
                if nd.k == Kind::Delim {
                    nd.set_open(false);
                    nd.set_close(false);
                    // what lies inside a pair or an earlier drop is out of reach already
                    if nd.flags & (F_SPAN | F_DROP) != 0 && (nd.s as usize) < k {
                        k = nd.s as usize;
                        continue;
                    }
                }
                if k <= oi {
                    break;
                }
                k -= 1;
            }
            nodes[ci].flags |= F_DROP;
            nodes[ci].s = oi as u32;
            ci += 1;
            continue;
        }

        // for '~' the count is in pairs (2 chars each); for */_ in chars
        let used = if c == b'~' {
            1
        } else if nodes[oi].n >= 2 && nodes[ci].n >= 2 {
            2
        } else {
            1
        };
        let tag = if c == b'~' {
            2
        } else if used == 2 {
            1
        } else {
            0
        };
        nodes[oi].n -= used as u32;
        nodes[ci].n -= used as u32;
        // the closer's `s` caches the outermost opener its run matched
        // (the search hop target); later matches of the same closer
        // chain strictly leftward, so keep the minimum
        if nodes[ci].flags & F_SPAN == 0 {
            nodes[ci].flags |= F_SPAN;
            nodes[ci].s = oi as u32;
        } else if (oi as u32) < nodes[ci].s {
            nodes[ci].s = oi as u32;
        }
        // chain the match onto the opener: `e` heads the chain (newest first).
        // `s` is NOT touched here: a run that closes one pair and opens another
        // (the `***` in `*a***b*c`) keeps its hop target, and overwriting it
        // lets a later closer reach inside the captured range and misnest
        let head = nodes[oi].e;
        nodes[oi].e = ms.len() as u32;
        ms.push(M { ci: ci as u32, tag, next: head });
        // this closer's next search starts at the opener it took, which is looked at again: it may be
        // the closer of an earlier pair, and its hop target is what steps over that pair's interior
        resume_ci = ci;
        resume_j = oi + 1;
        // a closer with characters left can match again immediately
        if nodes[ci].n == 0 {
            ci += 1;
        }
    }
    // and that is the whole pass: no walk back into the ranges that matched
    // (see the doc comment above for why the interior is already settled)
}

// scan helpers

/// decode the codepoint ending just before byte index i
pub(super) fn char_before(t: &[u8], i: usize) -> Option<char> {
    if i == 0 {
        return None;
    }
    let b = t[i - 1];
    if b.is_ascii() {
        return Some(b as char);
    }
    let mut s = i - 1;
    while s > 0 && (t[s] & 0xC0) == 0x80 {
        s -= 1;
    }
    std::str::from_utf8(&t[s..i]).ok().and_then(|st| st.chars().next())
}

/// decode the codepoint starting at byte index j
pub(crate) fn char_after(t: &[u8], j: usize) -> Option<char> {
    let b = *t.get(j)?;
    if b.is_ascii() {
        return Some(b as char);
    }
    let n: usize = if b >= 0xF0 {
        4
    } else if b >= 0xE0 {
        3
    } else if b >= 0xC0 {
        2
    } else {
        return None; // stray continuation byte
    };
    if j + n > t.len() {
        return None;
    }
    std::str::from_utf8(&t[j..j + n]).ok().and_then(|st| st.chars().next())
}

pub(super) fn c_ws(c: Option<char>) -> bool {
    c.is_none_or(is_ws)
}

/// whitespace as cmark has it: the Zs class and tab, line feed, form feed and carriage return
fn is_ws(c: char) -> bool {
    autolink::is_space_cp(c as u32)
}

/// the spec's Unicode punctuation and symbol categories. everything else that is no letter is
/// *neither* punctuation nor whitespace: a control byte (`_>_\x01` is no emphasis), a combining
/// mark, a variation selector. taking marks for punctuation kept `**` literal after a decomposed
/// accent, an emoji with U+FE0F and many Thai and Devanagari syllables
pub(crate) fn c_punct(c: Option<char>) -> bool {
    c.is_none_or(|c| match c {
        ch if ch.is_ascii() => is_ascii_punct(ch as u8),
        ch => {
            let c = ch as u32;
            let k = PUNCT.partition_point(|&(_, hi)| hi < c);
            k < PUNCT.len() && PUNCT[k].0 <= c
        }
    })
}

/// (left-flanking, right-flanking) for a delimiter run t[i..j]
pub(super) fn flanking(t: &[u8], i: usize, j: usize) -> (bool, bool) {
    flank_chars(char_before(t, i), char_after(t, j))
}

/// the same from the two characters around the run
pub(super) fn flank_chars(before: Option<char>, after: Option<char>) -> (bool, bool) {
    flank_with(before, after, c_punct)
}

/// flanking with a choice of what punctuation is
pub(super) fn flank_with(before: Option<char>, after: Option<char>, punct: fn(Option<char>) -> bool) -> (bool, bool) {
    let left = match after {
        Some(a) => !is_ws(a) && (c_ws(before) || punct(before) || !punct(Some(a))),
        None => false,
    };
    let right = match before {
        Some(b) => !is_ws(b) && (c_ws(after) || punct(after) || !punct(Some(b))),
        None => false,
    };
    (left, right)
}

/// punctuation as cmark-gfm 0.29 has it: the Unicode P classes only, so a symbol or an emoji is not
/// punctuation. it decides whether a run of tildes can open or close strikethrough
pub(super) fn p_punct(c: Option<char>) -> bool {
    c.is_none_or(|c| autolink::is_punct_cp(c as u32))
}

/// the character before `t[i]` with any run of tildes in front of it stepped over, as cmark-gfm
/// does for `*` and `_` once strikethrough is on: a tilde is invisible to their flanking.
/// nothing but tildes before it counts as a line start
pub(super) fn char_before_skip_tilde(t: &[u8], i: usize) -> Option<char> {
    let mut p = i;
    while p > 0 && t[p - 1] == b'~' {
        p -= 1;
    }
    char_before(t, p)
}

pub(super) fn char_after_skip_tilde(t: &[u8], j: usize) -> Option<char> {
    let mut p = j;
    while p < t.len() && t[p] == b'~' {
        p += 1;
    }
    char_after(t, p)
}

pub(super) fn precedes_punct(t: &[u8], i: usize) -> bool {
    c_punct(char_before(t, i)) && i > 0
}

pub(super) fn follows_punct(t: &[u8], j: usize) -> bool {
    j < t.len() && c_punct(char_after(t, j))
}

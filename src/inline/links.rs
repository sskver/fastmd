//! links, images and reference lookup: bracket matching, inline tails and definitions

use super::*;

impl Converter<'_> {
    // ----------------------------------------------------------------
    // links and images
    // ----------------------------------------------------------------

    /// at t[i] == ']', match against the bracket stack (commonmark.js
    /// parseCloseBracket): inactive or failed openers are popped and stay
    /// as literal text; on success the link/image forms and, for links,
    /// all earlier link openers are deactivated (no links in links).
    pub(super) fn try_link(
        &mut self,
        t: &[u8],
        out: &mut [N],
        brackets: &mut Vec<usize>,
        i: usize,
        rp: usize,
    ) -> Option<usize> {
        let oi = *brackets.last()?;
        if !out[oi].active() {
            brackets.pop(); // dead opener: ']' is literal, opener stays '[' text
            // the stack only shrinks from the top, so a watermark above the
            // new end covers entries that are all still deactivated
            self.dead_upto = self.dead_upto.min(brackets.len());
            return None;
        }
        let is_image = out[oi].n == 1;
        let label_start = out[oi].e as usize;
        let opener_s = out[oi].s as usize;

        enum Wk<'a> {
            Inline(&'a [u8], Option<&'a [u8]>),
            Ref(std::rc::Rc<refs::Def>),
        }
        let mut matched: Option<(Wk, usize)> = None;
        // inline form: ( dest [title] ) - needs a ')' somewhere ahead,
        // and the cursor says where the first one is
        if matched.is_none() && t.get(i + 1) == Some(&b'(') {
            let rp = if rp > i + 1 { rp } else { simd_find(t, i + 2, RP) };
            if rp < t.len() {
                if let Some((d, ti, end)) = parse_inline_tail(t, i + 2) {
                    matched = Some((Wk::Inline(d, ti), end));
                }
            }
        }
        // reference forms: [label], [], or shortcut
        if matched.is_none() {
            let text_label = &t[label_start..i];
            let mut reflabel: Option<(&[u8], usize)> = None;
            if t.get(i + 1) == Some(&b'[') {
                if let Some(cl2) = label_end(t, i + 1, MAX_LABEL) {
                    let lab = &t[i + 2..cl2];
                    if !lab.trim_ascii().is_empty() {
                        reflabel = Some((lab, cl2 + 1));
                    } else if !out[oi].after() {
                        reflabel = Some((text_label, cl2 + 1)); // collapsed
                    }
                }
            }
            if reflabel.is_none() && !out[oi].after() {
                reflabel = Some((text_label, i + 1)); // shortcut
            }
            if let Some((lab, end)) = reflabel {
                if let Some(def) = self.lookup_ref(lab) {
                    if def.size <= self.ref_budget {
                        self.ref_budget -= def.size;
                        matched = Some((Wk::Ref(def), end));
                    }
                }
            }
        }

        match matched {
            Some((wk, next)) => {
                let mut p = N::new_pay(&mut self.paypool);
                match wk {
                    Wk::Inline(d, ti) => {
                        refs::clean_dest_into(d, &mut p.dest);
                        if let Some(x) = ti {
                            let mut tv = Vec::new();
                            refs::clean_dest_into(x, &mut tv);
                            p.title = Some(tv);
                        }
                    }
                    Wk::Ref(def) => {
                        p.dest.extend_from_slice(&def.dest);
                        p.title = def.title.clone();
                    }
                }
                // the opener node becomes the link in place: its children
                // are nodes[oi+1 .. out.len()), recorded in `e`, so nothing
                // moves and later appends land past the range
                brackets.pop();
                self.dead_upto = self.dead_upto.min(brackets.len());
                if !is_image {
                    // no links inside links: every earlier link opener dies.
                    // the whole prefix under the opener just resolved is
                    // already dead, so the walk starts at the watermark: each
                    // opener is deactivated once, where walking the whole stack
                    // per link was quadratic on "[]()[" * n
                    let from = self.dead_upto;
                    for &b in brackets.iter().skip(from) {
                        if out[b].k == Kind::Open && out[b].n == 0 {
                            out[b].set_active(false);
                        }
                    }
                    self.dead_upto = brackets.len();
                }
                let ce = out.len() as u32;
                let nd = &mut out[oi];
                nd.k = if is_image { Kind::Image } else { Kind::Link };
                nd.s = opener_s as u32;
                nd.e = ce;
                nd.pay = Some(p);
                Some(next)
            }
            None => {
                brackets.pop(); // failed: opener becomes literal '[' text
                self.dead_upto = self.dead_upto.min(brackets.len());
                None
            }
        }
    }

    pub(crate) fn lookup_ref(&mut self, label: &[u8]) -> Option<std::rc::Rc<refs::Def>> {
        let key = refs::normalize_into(label, &mut self.normbuf);
        if let Some(def) = self.refs.get(key) {
            return Some(def.clone());
        }
        None
    }

}

/// cmark's MAX_LINK_LABEL_LENGTH: a link label longer than this never
/// matches, so the search for the closing bracket stops instead of
/// running to the end of the input
pub(crate) const MAX_LABEL: usize = 1000;

/// the `]` that closes the link label opened at `t[i]`, if the label is at most `limit` bytes. a
/// label holds no unescaped `[`, so one ends the search: `[foo][bar[baz]]` is a link `foo` and then text
pub(crate) fn label_end(t: &[u8], i: usize, limit: usize) -> Option<usize> {
    // `limit` bytes of label and the bracket behind them
    let end = (i + 1 + limit + 1).min(t.len());
    let mut j = i + 1;
    while j < end {
        match t[j] {
            b'\\' => j += 2,
            b'[' => return None,
            b']' => return Some(j),
            _ => j += 1,
        }
    }
    None
}

/// parse `( dest [title] )` starting just past the '('; returns
/// (dest, title, index past the closing ')') as borrowed slices
pub(super) type Tail<'a> = (&'a [u8], Option<&'a [u8]>, usize);

pub(crate) fn parse_inline_tail(t: &[u8], pos: usize) -> Option<Tail<'_>> {
    let j = skip_ws(t, pos);
    let (dest, after_dest) = if t.get(j) == Some(&b')') {
        (&b""[..], j)
    } else {
        let d = refs::parse_dest(&t[j..])?;
        (d, j + d.len())
    };
    let mut title = None;
    let k = skip_ws(t, after_dest);
    // whitespace before the closing paren is fine without a title too
    let mut m = k;
    if k > after_dest {
        if let Some((inner, end)) = parse_quoted_full(&t[k..]) {
            title = Some(inner);
            m = skip_ws(t, k + end);
        }
    }
    if t.get(m) != Some(&b')') {
        return None;
    }
    Some((dest, title, m + 1))
}

pub(super) fn skip_ws(t: &[u8], mut j: usize) -> usize {
    while j < t.len() && matches!(t[j], b' ' | b'\t' | b'\n' | b'\r') {
        j += 1;
    }
    j
}

/// a quoted string `"..."`, `'...'`, `(...)` at the start of `s`; (inner, bytes
/// consumed). a parenthesized title may not contain unescaped parens, so
/// `(t(x))` is no title at all (spec, and cmark agrees)
pub(super) fn parse_quoted_full(s: &[u8]) -> Option<(&[u8], usize)> {
    let close = match s.first()? {
        b'"' => b'"',
        b'\'' => b'\'',
        b'(' => b')',
        _ => return None,
    };
    let parens = close == b')';
    let mut i = 1;
    while i < s.len() {
        match s[i] {
            b'\\' if i + 1 < s.len() => i += 2,
            b'(' if parens => return None,
            b if b == close => return Some((&s[1..i], i + 1)),
            _ => i += 1,
        }
    }
    None
}

/// `[A-Za-z][A-Za-z0-9.+-]{1,31}:` per the URI autolink grammar
pub(super) fn has_uri_scheme(s: &[u8]) -> bool {
    if s.is_empty() || !s[0].is_ascii_alphabetic() {
        return false;
    }
    let mut i = 1;
    while i < s.len() && i < 32 && (s[i].is_ascii_alphanumeric() || matches!(s[i], b'.' | b'+' | b'-'))
    {
        i += 1;
    }
    i > 1 && i < s.len() && s[i] == b':'
}

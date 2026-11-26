//! inline span parsing with the CommonMark delimiter-stack algorithm:
//! scan into a node list, resolve emphasis by matching openers/closers,
//! then emit straight into the output buffer.

use super::entities::try_entity;
use super::{html, refs, Converter, ESC_ATTR, ESC_DECODE, ESC_TEXT};

const ESC_INLINE: u8 = ESC_TEXT | ESC_DECODE;
const ESC_TITLE: u8 = ESC_ATTR | ESC_DECODE;

/// Escape `&`, `<`, `>` (and `"` when `mask` includes ESC_ATTR).
pub fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    escape_html_to(s.as_bytes(), &mut out, ESC_TEXT);
    out
}

/// index of the first byte equal to any of `needles` at or after `from`,
/// or `s.len()`; SSE2 on x86_64 (baseline there, no runtime detection),
/// scalar elsewhere
#[cfg(target_arch = "x86_64")]
#[inline]
pub(crate) fn simd_find<const N: usize>(s: &[u8], from: usize, needles: [u8; N]) -> usize {
    use std::arch::x86_64::*;
    debug_assert!(N > 0);
    let n = s.len();
    let mut i = from;
    // bitmap for the sub-16-byte tail (constant-folded at literal call sites)
    let (mut lo, mut hi) = (0u64, 0u64);
    {
        let mut k = 0;
        while k < N {
            let b = needles[k];
            if b < 64 {
                lo |= 1 << b;
            } else if b < 128 {
                hi |= 1 << (b - 64);
            }
            k += 1;
        }
    }
    unsafe {
        let vs: [__m128i; N] = std::array::from_fn(|k| _mm_set1_epi8(needles[k] as i8));
        while i + 16 <= n {
            let ch = _mm_loadu_si128(s.as_ptr().add(i) as *const __m128i);
            let mut m = _mm_cmpeq_epi8(ch, vs[0]);
            let mut k = 1;
            while k < N {
                m = _mm_or_si128(m, _mm_cmpeq_epi8(ch, vs[k]));
                k += 1;
            }
            let bits = _mm_movemask_epi8(m) as u32;
            if bits != 0 {
                return i + bits.trailing_zeros() as usize;
            }
            i += 16;
        }
    }
    while i < n {
        let b = s[i];
        let hit = if b < 64 {
            (lo >> b) & 1
        } else if b < 128 {
            (hi >> (b - 64)) & 1
        } else {
            0 // non-ASCII bytes are never in any of our sets
        };
        if hit != 0 {
            return i;
        }
        i += 1;
    }
    n
}

#[cfg(not(target_arch = "x86_64"))]
#[inline]
pub(crate) fn simd_find<const N: usize>(s: &[u8], from: usize, needles: [u8; N]) -> usize {
    let mut i = from;
    while i < s.len() {
        if needles.contains(&s[i]) {
            return i;
        }
        i += 1;
    }
    s.len()
}

/// like simd_find but looks for the first byte NOT in the set
#[cfg(target_arch = "x86_64")]
#[inline]
pub(crate) fn simd_find_not<const N: usize>(s: &[u8], from: usize, needles: [u8; N]) -> usize {
    use std::arch::x86_64::*;
    let n = s.len();
    let mut i = from;
    let (mut lo, mut hi) = (0u64, 0u64);
    {
        let mut k = 0;
        while k < N {
            let b = needles[k];
            if b < 64 {
                lo |= 1 << b;
            } else if b < 128 {
                hi |= 1 << (b - 64);
            }
            k += 1;
        }
    }
    unsafe {
        let vs: [__m128i; N] = std::array::from_fn(|k| _mm_set1_epi8(needles[k] as i8));
        while i + 16 <= n {
            let ch = _mm_loadu_si128(s.as_ptr().add(i) as *const __m128i);
            let mut m = _mm_cmpeq_epi8(ch, vs[0]);
            let mut k = 1;
            while k < N {
                m = _mm_or_si128(m, _mm_cmpeq_epi8(ch, vs[k]));
                k += 1;
            }
            let bits = !(_mm_movemask_epi8(m) as u32) & 0xFFFF;
            if bits != 0 {
                return i + bits.trailing_zeros() as usize;
            }
            i += 16;
        }
    }
    while i < n {
        let b = s[i];
        let in_set = if b < 64 {
            (lo >> b) & 1 != 0
        } else if b < 128 {
            (hi >> (b - 64)) & 1 != 0
        } else {
            false
        };
        if !in_set {
            return i;
        }
        i += 1;
    }
    n
}

#[cfg(not(target_arch = "x86_64"))]
#[inline]
pub(crate) fn simd_find_not<const N: usize>(s: &[u8], from: usize, needles: [u8; N]) -> usize {
    let mut i = from;
    while i < s.len() {
        if !needles.contains(&s[i]) {
            return i;
        }
        i += 1;
    }
    s.len()
}

const ESC_SET: [u8; 4] = [b'&', b'<', b'>', b'"'];
const NL: [u8; 1] = [b'\n'];

/// push a verified-UTF-8 run (slices are always split at ASCII bytes)
#[inline]
fn push_run(out: &mut String, s: &[u8]) {
    // SAFETY: caller guarantees s is valid UTF-8 (split at ASCII)
    out.push_str(unsafe { std::str::from_utf8_unchecked(s) });
}

/// bytes that force the full inline scanner
const INLINE_SET: [u8; 9] = [b'\\', b'`', b'*', b'_', b'~', b'[', b']', b'!', b'<'];
/// INLINE_SET plus newline: every byte the scanner itself must visit
const SCAN_SET: [u8; 10] = [b'\\', b'`', b'*', b'_', b'~', b'[', b']', b'!', b'<', b'\n'];

/// a newline preceded by a space: the soft/hard break handling must trim
/// it, so the plain fast path cannot be used
fn has_trailing_space_nl(t: &[u8]) -> bool {
    let mut i = simd_find(t, 0, NL);
    while i < t.len() {
        if i > 0 && t[i - 1] == b' ' {
            return true;
        }
        i = simd_find(t, i + 1, NL);
    }
    false
}

pub(crate) fn escape_html_to(s: &[u8], out: &mut String, mask: u8) {
    let decode = mask & ESC_DECODE != 0;
    let mut start = 0;
    let mut i = simd_find(s, 0, ESC_SET);
    while i < s.len() {
        if s[i] == b'&' && decode {
            if let Some((consumed, decoded)) = try_entity(&s[i..]) {
                if start < i {
                    // SAFETY: split at ASCII '&' as above
                    push_run(out, &s[start..i]);
                }
                // decoded text is content again: HTML-special results
                // (&lt;, &amp, &#60;) must go back escaped
                for c in decoded.chars() {
                    match c {
                        '&' => out.push_str("&amp;"),
                        '<' => out.push_str("&lt;"),
                        '>' => out.push_str("&gt;"),
                        '"' => out.push_str("&quot;"),
                        c => out.push(c),
                    }
                }
                start = i + consumed;
                i = simd_find(s, start, ESC_SET);
                continue;
            }
        }
        let entity = match s[i] {
            b'&' => "&amp;",
            b'<' => "&lt;",
            b'>' => "&gt;",
            _ => "&quot;", // only & < > " are ever scanned
        };
        // SAFETY: `s` comes from a &str (or a recursion buffer built from
        // &str content) and we only split at ASCII bytes, so every slice
        // here is valid UTF-8.
        if start < i {
            push_run(out, &s[start..i]);
        }
        out.push_str(entity);
        start = i + 1;
        i = simd_find(s, start, ESC_SET);
    }
    if start < s.len() {
        out.push_str(unsafe { std::str::from_utf8_unchecked(&s[start..]) });
    }
}

pub(crate) fn is_ascii_punct(b: u8) -> bool {
    matches!(b, b'!'..=b'/' | b':'..=b'@' | b'['..=b'`' | b'{'..=b'~')
}


// ----------------------------------------------------------------------
// inline node tree
// ----------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Text,     // raw text, t[s..e]
    Esc,      // escaped single char (c)
    Delim,    // delimiter run: c, n remaining, orig length, open/close flags
    Code,     // code span content t[s..e]
    Html,     // raw html passthrough t[s..e]
    Autolink, // autolink inner t[s..e]
    Link,     // children are the label
    Image,    // children are the alt
    Emph,
    Strong,
    Del,
    Soft, // soft line break
    Br,   // hard line break
    Open, // literal '[' or '![', n = is_image
}

/// compact inline node: 32 bytes; the payload (dest/title/children) is
/// boxed only for the kinds that need it, so text runs and delimiter runs
/// allocate nothing
pub(crate) struct N {
    k: Kind,
    c: u8,
    flags: u8, // bit0 open, bit1 close, bit2 active, bit3 after
    s: u32,
    e: u32,
    n: u32,
    orig: u32,
    pay: Option<Box<Pay>>,
}

pub(crate) struct Pay {
    dest: Vec<u8>,
    title: Option<Vec<u8>>,
    children: Vec<N>,
}

const F_OPEN: u8 = 1;
const F_CLOSE: u8 = 2;
const F_ACTIVE: u8 = 4;
const F_AFTER: u8 = 8;

impl N {
    fn new(k: Kind, s: usize, e: usize) -> N {
        N {
            k,
            c: 0,
            flags: F_ACTIVE,
            s: s as u32,
            e: e as u32,
            n: 0,
            orig: 0,
            pay: None,
        }
    }
    #[inline]
    fn open(&self) -> bool {
        self.flags & F_OPEN != 0
    }
    #[inline]
    fn close(&self) -> bool {
        self.flags & F_CLOSE != 0
    }
    #[inline]
    fn active(&self) -> bool {
        self.flags & F_ACTIVE != 0
    }
    #[inline]
    fn after(&self) -> bool {
        self.flags & F_AFTER != 0
    }
    #[inline]
    fn set_open(&mut self, v: bool) {
        self.flags = (self.flags & !F_OPEN) | v as u8;
    }
    #[inline]
    fn set_close(&mut self, v: bool) {
        self.flags = (self.flags & !F_CLOSE) | ((v as u8) << 1);
    }
    #[inline]
    fn set_active(&mut self, v: bool) {
        self.flags = (self.flags & !F_ACTIVE) | ((v as u8) << 2);
    }
    #[inline]
    fn set_after(&mut self, v: bool) {
        self.flags = (self.flags & !F_AFTER) | ((v as u8) << 3);
    }
    #[inline]
    fn pay(&self) -> &Pay {
        self.pay.as_ref().unwrap()
    }
    /// grab a Pay box, recycling one from the pool when possible so the
    /// inner Vecs keep their capacity across paragraphs
    #[inline]
    fn new_pay(pool: &mut Vec<Box<Pay>>) -> Box<Pay> {
        match pool.pop() {
            Some(p) => {
                let mut p = p;
                p.dest.clear();
                p.title = None;
                p.children.clear();
                p
            }
            None => Box::new(Pay { dest: Vec::new(), title: None, children: Vec::new() }),
        }
    }
}

/// return every Pay box in the tree to the pool
fn recycle(nodes: &mut Vec<N>, pool: &mut Vec<Box<Pay>>) {
    for nd in nodes.iter_mut() {
        if let Some(mut p) = nd.pay.take() {
            recycle(&mut p.children, pool);
            p.children.clear();
            p.dest.clear();
            p.title = None;
            pool.push(p);
        }
    }
}

impl Converter {
    pub(crate) fn inline(&mut self, t: &[u8]) {
        // fast path: no inline syntax at all -> straight escape+decode
        let plain =
            simd_find(t, 0, INLINE_SET) == t.len() && !has_trailing_space_nl(t);
        if plain {
            escape_html_to(t, &mut self.out, ESC_INLINE);
            return;
        }
        let mut nodes = std::mem::take(&mut self.nodebuf);
        nodes.clear();
        let saw_emph = self.scan_into(t, &mut nodes);
        if saw_emph {
            nodes = process_emphasis(nodes, &mut self.paypool);
        }
        self.emit(t, &mut nodes);
        self.nodebuf = nodes;
    }

    // ----------------------------------------------------------------
    // scan
    // ----------------------------------------------------------------

    fn scan_into(&mut self, t: &[u8], out: &mut Vec<N>) -> bool {
        out.clear();
        let n = t.len();
        let mut brackets = std::mem::take(&mut self.bracketbuf);
        brackets.clear();
        let mut ts = 0; // text run start
        let mut i = simd_find(t, 0, SCAN_SET);
        let mut saw_emph = false; // any */_ delimiter seen

        while i < n {
            match t[i] {
                b'\\' if i + 1 < n && t[i + 1] == b'\n' => {
                    let k = trim_spaces(t, ts, i);
                    if k > ts {
                        out.push(N::new(Kind::Text, ts, k));
                    }
                    out.push(N::new(Kind::Br, k, i + 2));
                    i += 2;
                    while t.get(i) == Some(&b' ') {
                        i += 1;
                    }
                    ts = i;
                }
                b'\\' if i + 1 < n && is_ascii_punct(t[i + 1]) => {
                    if i > ts {
                        out.push(N::new(Kind::Text, ts, i));
                    }
                    let mut nd = N::new(Kind::Esc, i + 1, i + 2);
                    nd.c = t[i + 1];
                    out.push(nd);
                    i += 2;
                    ts = i;
                }
                b'`' => {
                    if let Some((close, next)) = code_span(t, i) {
                        if i > ts {
                            out.push(N::new(Kind::Text, ts, i));
                        }
                        let (cs, ce) = code_bounds(t, i, close);
                        out.push(N::new(Kind::Code, cs, ce));
                        i = next;
                        ts = i;
                    } else {
                        // no matching closer: the whole run is literal text
                        i += run_len(t, i, b'`');
                    }
                }
                b'*' | b'_' | b'~' => {
                    let c = t[i];
                    let k = run_len(t, i, c);
                    if c == b'~' && k < 2 {
                        i += 1;
                        i = simd_find(t, i, SCAN_SET);
                        continue;
                    }
                    if i > ts {
                        out.push(N::new(Kind::Text, ts, i));
                    }
                    let (lf, rf) = flanking(t, i, i + k);
                    let (can_open, can_close) = if c == b'_' {
                        (lf && (!rf || precedes_punct(t, i)), rf && (!lf || follows_punct(t, i + k)))
                    } else {
                        (lf, rf)
                    };
                    if c == b'~' {
                        // strikethrough: pairs only
                        let mut nd = N::new(Kind::Delim, i, i + k);
                        nd.c = c;
                        nd.n = (k / 2) as u32;
                        nd.orig = k as u32;
                        nd.set_open(can_open && k % 2 == 0);
                        nd.set_close(can_close && k % 2 == 0);
                        out.push(nd);
                        if k % 2 == 1 {
                            let mut lit = N::new(Kind::Esc, i + k - 1, i + k);
                            lit.c = b'~';
                            out.push(lit);
                        }
                        if k >= 2 {
                            saw_emph = true; // resolution needed for ~~ pairs
                        }
                    } else {
                        let mut nd = N::new(Kind::Delim, i, i + k);
                        nd.c = c;
                        nd.n = k as u32;
                        nd.orig = k as u32;
                        nd.set_open(can_open);
                        nd.set_close(can_close);
                        out.push(nd);
                        saw_emph = true;
                    }
                    i += k;
                    ts = i;
                }
                b'!' if t.get(i + 1) == Some(&b'[') => {
                    if i > 0 && t[i - 1] == b'\\' {
                        i += 1; // escaped '!' stays literal text
                        i = simd_find(t, i, SCAN_SET);
                        continue;
                    }
                    // image opener: the '!' belongs to the link node
                    if i > ts {
                        out.push(N::new(Kind::Text, ts, i));
                    }
                    let mut nd = N::new(Kind::Open, i, i + 2);
                    nd.n = 1;
                    if let Some(&top) = brackets.last() {
                        out[top].set_after(true);
                    }
                    brackets.push(out.len());
                    out.push(nd);
                    i += 2; // past '!' and '['
                    ts = i;
                }
                b'[' => {
                    if i > ts {
                        out.push(N::new(Kind::Text, ts, i));
                    }
                    if let Some(&top) = brackets.last() {
                        out[top].set_after(true);
                    }
                    brackets.push(out.len());
                    out.push(N::new(Kind::Open, i, i + 1));
                    i += 1;
                    ts = i;
                }
                b']' => {
                    if i > ts {
                        out.push(N::new(Kind::Text, ts, i));
                    }
                    match self.try_link(t, out, &mut brackets, i) {
                        Some(next) => {
                            i = next;
                            ts = i;
                        }
                        None => {
                            let mut nd = N::new(Kind::Esc, i, i + 1);
                            nd.c = b']';
                            out.push(nd);
                            i += 1;
                            ts = i;
                        }
                    }
                }
                b'<' => {
                    if let Some((node, next)) = self.lt_handler(t, i) {
                        if i > ts {
                            out.push(N::new(Kind::Text, ts, i));
                        }
                        out.push(node);
                        i = next;
                        ts = i;
                    } else {
                        i += 1;
                    }
                }
                b'\n' => {
                    let k = trim_spaces(t, ts, i);
                    if k > ts {
                        out.push(N::new(Kind::Text, ts, k));
                    }
                    let kind = if i - k >= 2 { Kind::Br } else { Kind::Soft };
                    out.push(N::new(kind, k, i + 1));
                    i += 1;
                    while t.get(i) == Some(&b' ') {
                        i += 1;
                    }
                    ts = i;
                }
                _ => i += 1, // stray '\', '!', '<': literal text
            }
            i = simd_find(t, i, SCAN_SET);
        }
        if n > ts {
            out.push(N::new(Kind::Text, ts, n));
        }
        self.bracketbuf = brackets;
        saw_emph
    }

    fn lt_handler(&mut self, t: &[u8], i: usize) -> Option<(N, usize)> {
        if let Some(next) = self.autolink_bounds(t, i) {
            return Some((N::new(Kind::Autolink, i + 1, next - 1), next));
        }
        if let Some(next) = html::inline_raw_bounds(t, i) {
            return Some((N::new(Kind::Html, i, next), next));
        }
        None
    }

    // ----------------------------------------------------------------
    // links and images
    // ----------------------------------------------------------------

    /// at t[i] == ']', match against the bracket stack (commonmark.js
    /// parseCloseBracket): inactive or failed openers are popped and stay
    /// as literal text; on success the link/image forms and, for links,
    /// all earlier link openers are deactivated (no links in links).
    fn try_link(
        &mut self,
        t: &[u8],
        out: &mut Vec<N>,
        brackets: &mut Vec<usize>,
        i: usize,
    ) -> Option<usize> {
        let oi = *brackets.last()?;
        if !out[oi].active() {
            brackets.pop(); // dead opener: ']' is literal, opener stays '[' text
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
        // inline form: ( dest [title] )
        if matched.is_none() && t.get(i + 1) == Some(&b'(') {
            if let Some((d, ti, end)) = parse_inline_tail(t, i + 2) {
                matched = Some((Wk::Inline(d, ti), end));
            }
        }
        // reference forms: [label], [], or shortcut
        if matched.is_none() {
            let text_label = &t[label_start..i];
            let mut reflabel: Option<(&[u8], usize)> = None;
            if t.get(i + 1) == Some(&b'[') {
                if let Some(cl2) = match_bracket(t, i + 1, b'[', b']') {
                    let lab = &t[i + 2..cl2];
                    if !lab.is_empty() {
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
                    matched = Some((Wk::Ref(def), end));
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
                p.children.extend(out.drain(oi + 1..));
                out.remove(oi);
                brackets.pop();
                if !is_image {
                    for &b in brackets.iter() {
                        if out[b].n == 0 {
                            out[b].set_active(false);
                        }
                    }
                }
                let mut node = N::new(
                    if is_image { Kind::Image } else { Kind::Link },
                    opener_s,
                    next,
                );
                node.pay = Some(p);
                out.push(node);
                Some(next)
            }
            None => {
                brackets.pop(); // failed: opener becomes literal '[' text
                None
            }
        }
    }

    fn lookup_ref(&mut self, label: &[u8]) -> Option<std::rc::Rc<refs::Def>> {
        let key = refs::normalize_into(label, &mut self.normbuf);
        if let Some(def) = self.refs.get(key) {
            return Some(def.clone());
        }
        if !self.scanned {
            // first unresolved reference: its definition may still be
            // ahead of us (forward reference) - scan the rest of the
            // document now. definitions behind us were already collected
            // by blocks() as it consumed them
            self.scanned = true;
            for (k, v) in refs::scan(&self.doc[self.consumed..]) {
                self.refs.entry(k).or_insert(v);
            }
            return self.refs.get(key).cloned();
        }
        None
    }

    /// autolink `<https://...>` or `<foo@bar.baz>`; returns index past `>`.
    fn autolink_bounds(&self, t: &[u8], i: usize) -> Option<usize> {
        let mut j = i + 1;
        while j < t.len() && t[j] != b'>' && t[j] > b' ' {
            j += 1;
        }
        if j >= t.len() || t[j] != b'>' {
            return None;
        }
        let inner = &t[i + 1..j];
        if inner.is_empty() {
            return None;
        }
        // URI autolinks may contain backslashes and quotes (they end up
        // percent-encoded in the href); email addresses may not
        if has_uri_scheme(inner) {
            return Some(j + 1);
        }
        if !inner.contains(&b':')
            && inner.contains(&b'@')
            && !inner.contains(&b'"')
            && !inner.contains(&b'\\')
        {
            return Some(j + 1);
        }
        None
    }

    // ----------------------------------------------------------------
    // emit
    // ----------------------------------------------------------------

    fn emit(&mut self, t: &[u8], nodes: &mut [N]) {
        for nd in nodes.iter_mut() {
            match nd.k {
                Kind::Text => escape_html_to(&t[nd.s as usize..nd.e as usize], &mut self.out, ESC_INLINE),
                Kind::Esc => {
                    // escaped punctuation is ordinary text: `"` `<` `>` come
                    // back as entities, never raw
                    let bytes = [nd.c];
                    escape_html_to(&bytes, &mut self.out, ESC_TEXT);
                }
                Kind::Open => {
                    if nd.n == 1 {
                        self.out.push_str("![");
                    } else {
                        self.out.push('[');
                    }
                }
                Kind::Delim => {
                    // for '~' the count is pairs; '*' and '_' count chars
                    let rep = if nd.c == b'~' { nd.n * 2 } else { nd.n };
                    for _ in 0..rep {
                        self.out.push(nd.c as char);
                    }
                }
                Kind::Code => {
                    self.out.push_str("<code>");
                    write_code_content(&mut self.out, &t[nd.s as usize..nd.e as usize]);
                    self.out.push_str("</code>");
                }
                Kind::Html => self.out.push_str(unsafe {
                    std::str::from_utf8_unchecked(&t[nd.s as usize..nd.e as usize])
                }),
                Kind::Autolink => {
                    let inner = &t[nd.s as usize..nd.e as usize];
                    self.out.push_str("<a href=\"");
                    if !has_uri_scheme(inner) {
                        self.out.push_str("mailto:");
                    }
                    let mark = self.out.len();
                    encode_dest(&mut self.out, inner);
                    // autolink hrefs escape & (unlike plain destinations)
                    let href = self.out.split_off(mark);
                    self.out.push_str(&href.replace('&', "&amp;"));
                    self.out.push_str("\">");
                    escape_html_to(inner, &mut self.out, ESC_TEXT);
                    self.out.push_str("</a>");
                }
                Kind::Link => {
                    let mut p = nd.pay.take().unwrap();
                    self.out.push_str("<a href=\"");
                    encode_dest(&mut self.out, &p.dest);
                    self.out.push('"');
                    if let Some(ti) = &p.title {
                        self.emit_title(ti);
                    }
                    self.out.push('>');
                    self.emit(t, &mut p.children);
                    self.out.push_str("</a>");
                    self.reclaim(p);
                }
                Kind::Image => {
                    let mut p = nd.pay.take().unwrap();
                    self.out.push_str("<img src=\"");
                    encode_dest(&mut self.out, &p.dest);
                    self.out.push_str("\" alt=\"");
                    self.emit_alt(t, &p.children);
                    self.out.push('"');
                    if let Some(ti) = &p.title {
                        self.emit_title(ti);
                    }
                    self.out.push_str(" />");
                    recycle(&mut p.children, &mut self.paypool);
                    self.reclaim(p);
                }
                Kind::Emph => {
                    let mut p = nd.pay.take().unwrap();
                    self.out.push_str("<em>");
                    self.emit(t, &mut p.children);
                    self.out.push_str("</em>");
                    self.reclaim(p);
                }
                Kind::Strong => {
                    let mut p = nd.pay.take().unwrap();
                    self.out.push_str("<strong>");
                    self.emit(t, &mut p.children);
                    self.out.push_str("</strong>");
                    self.reclaim(p);
                }
                Kind::Del => {
                    let mut p = nd.pay.take().unwrap();
                    self.out.push_str("<del>");
                    self.emit(t, &mut p.children);
                    self.out.push_str("</del>");
                    self.reclaim(p);
                }
                Kind::Soft => self.out.push('\n'),
                Kind::Br => self.out.push_str("<br />\n"),
            }
        }
    }

    #[inline]
    fn reclaim(&mut self, mut p: Box<Pay>) {
        p.children.clear();
        p.dest.clear();
        p.title = None;
        self.paypool.push(p);
    }

    fn emit_title(&mut self, ti: &[u8]) {
        self.out.push_str(" title=\"");
        escape_html_to(ti, &mut self.out, ESC_TITLE);
        self.out.push('"');
    }

    /// image alt: the plain text content of the children, escaped for an
    /// attribute (links inside contribute their text, not markup)
    fn emit_alt(&mut self, t: &[u8], nodes: &[N]) {
        for nd in nodes {
            match nd.k {
                Kind::Text => {
                    escape_html_to(&t[nd.s as usize..nd.e as usize], &mut self.out, ESC_TITLE)
                }
                Kind::Esc => {
                    let bytes = [nd.c];
                    escape_html_to(&bytes, &mut self.out, ESC_TEXT);
                }
                Kind::Delim => {
                    let bytes = [nd.c];
                    // for '~' the count is pairs; '*' and '_' count chars
                    let rep = if nd.c == b'~' { nd.n * 2 } else { nd.n };
                    for _ in 0..rep {
                        escape_html_to(&bytes, &mut self.out, ESC_TEXT);
                    }
                }
                Kind::Open => self.out.push('['),
                Kind::Code => write_code_content(&mut self.out, &t[nd.s as usize..nd.e as usize]),
                // cmark's render_plain: raw HTML contributes nothing to
                // alt text; an autolink contributes its escaped URL
                Kind::Html => {}
                Kind::Autolink => escape_html_to(
                    &t[nd.s as usize..nd.e as usize],
                    &mut self.out,
                    ESC_TITLE,
                ),
                Kind::Link
                | Kind::Image
                | Kind::Emph
                | Kind::Strong
                | Kind::Del => self.emit_alt(t, &nd.pay().children),
                Kind::Soft | Kind::Br => self.out.push(' '),
            }
        }
    }
}

// ----------------------------------------------------------------------
// emphasis resolution (CommonMark "process emphasis")
// ----------------------------------------------------------------------

/// emphasis class floors (commonmark.js openers_bottom): after a closer
/// fails, openers at or before it are dead for closers of the same class
fn delim_class(nd: &N) -> usize {
    // six distinct buckets per delimiter char: (open|close) x (orig % 3)
    let base = if nd.c == b'_' {
        0
    } else if nd.c == b'*' {
        6
    } else {
        12
    };
    base + if nd.open() { 3 } else { 0 } + (nd.orig % 3) as usize
}

fn process_emphasis(mut nodes: Vec<N>, pool: &mut Vec<Box<Pay>>) -> Vec<N> {
    let mut bottom = [-1isize; 18];
    let mut ci = 0;
    while ci < nodes.len() {
        if nodes[ci].k != Kind::Delim || !nodes[ci].close() {
            ci += 1;
            continue;
        }
        let c = nodes[ci].c;
        let floor = bottom[delim_class(&nodes[ci])];
        let mut found = None;
        let mut j = ci;
        while j > 0 {
            j -= 1;
            if j as isize <= floor {
                break;
            }
            let od = &nodes[j];
            if od.k != Kind::Delim || !od.open() || od.c != c {
                continue;
            }
            let odd_match = (nodes[ci].open() || od.close())
                && nodes[ci].orig % 3 != 0
                && (od.orig + nodes[ci].orig) % 3 == 0;
            if !odd_match {
                found = Some(j);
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

        // for '~' the count is in pairs (2 chars each); for */_ in chars
        let used = if c == b'~' {
            1
        } else if nodes[oi].n >= 2 && nodes[ci].n >= 2 {
            2
        } else {
            1
        };
        let chars = if c == b'~' { 2 } else { used };
        let mut p = N::new_pay(pool);
        p.children.extend(nodes.drain(oi + 1..ci));
        ci = oi + 1;

        let ws = nodes[oi].e - chars as u32;
        let we = nodes[ci].s + chars as u32;
        nodes[oi].e = ws;
        nodes[oi].n -= used as u32;
        nodes[ci].s = we;
        nodes[ci].n -= used as u32;

        let kind = if c == b'~' {
            Kind::Del
        } else if used == 2 {
            Kind::Strong
        } else {
            Kind::Emph
        };
        let mut wrapper = N::new(kind, ws as usize, we as usize);
        wrapper.pay = Some(p);

        let closer_gone = nodes[ci].n == 0;
        if closer_gone {
            nodes.remove(ci);
        }
        let opener_gone = nodes[oi].n == 0;
        if opener_gone {
            nodes.remove(oi);
        }
        let at = if opener_gone { oi } else { oi + 1 };
        nodes.insert(at, wrapper);
        ci = at + 1;
    }

    // recurse into containers
    for nd in nodes.iter_mut() {
        if matches!(nd.k, Kind::Link | Kind::Image | Kind::Emph | Kind::Strong | Kind::Del) {
            if let Some(p) = nd.pay.as_mut() {
                if !p.children.is_empty() {
                    let ch = std::mem::take(&mut p.children);
                    p.children = process_emphasis(ch, pool);
                }
            }
        }
    }
    nodes
}

// ----------------------------------------------------------------------
// scan helpers
// ----------------------------------------------------------------------

/// decode the codepoint ending just before byte index i
fn char_before(t: &[u8], i: usize) -> Option<char> {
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
fn char_after(t: &[u8], j: usize) -> Option<char> {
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

fn c_ws(c: Option<char>) -> bool {
    c.map_or(true, |c| c.is_whitespace())
}

/// spec's Unicode punctuation/symbol categories, approximated
fn c_punct(c: Option<char>) -> bool {
    c.map_or(true, |c| !c.is_alphanumeric() && !c.is_whitespace())
}

/// (left-flanking, right-flanking) for a delimiter run t[i..j]
fn flanking(t: &[u8], i: usize, j: usize) -> (bool, bool) {
    let before = char_before(t, i);
    let after = char_after(t, j);
    let left = match after {
        Some(a) => !a.is_whitespace() && (c_ws(before) || c_punct(before) || !c_punct(Some(a))),
        None => false,
    };
    let right = match before {
        Some(b) => !b.is_whitespace() && (c_ws(after) || c_punct(after) || !c_punct(Some(b))),
        None => false,
    };
    (left, right)
}

fn precedes_punct(t: &[u8], i: usize) -> bool {
    c_punct(char_before(t, i)) && i > 0
}

fn follows_punct(t: &[u8], j: usize) -> bool {
    j < t.len() && c_punct(char_after(t, j))
}

/// end of t[from..to] with trailing spaces removed
fn trim_spaces(t: &[u8], from: usize, to: usize) -> usize {
    let mut k = to;
    while k > from && t[k - 1] == b' ' {
        k -= 1;
    }
    k
}

/// code span at t[i]: returns (closing-run start, index past it) or None
fn code_span(t: &[u8], i: usize) -> Option<(usize, usize)> {
    let k = run_len(t, i, b'`');
    let mut j = i + k;
    while j < t.len() {
        j = simd_find(t, j, [b'`'; 1]);
        if j >= t.len() {
            return None;
        }
        let r = run_len(t, j, b'`');
        if r == k {
            return Some((j, j + k));
        }
        j += r;
    }
    None
}

/// content bounds of the code span `i..close` with space stripping
fn code_bounds(t: &[u8], i: usize, close: usize) -> (usize, usize) {
    let k = run_len(t, i, b'`');
    let mut cs = i + k;
    let mut ce = close;
    let sp = |b: u8| b == b' ' || b == b'\n';
    if ce - cs >= 2 && sp(t[cs]) && sp(t[ce - 1]) && !t[cs..ce].iter().all(|&b| sp(b)) {
        cs += 1;
        ce -= 1;
    }
    (cs, ce)
}

fn match_bracket(t: &[u8], i: usize, open: u8, close: u8) -> Option<usize> {
    // fast path: the common case has no nesting, no escapes and no other
    // bracket type between - the first `close` byte found is the match
    let j = simd_find(t, i, [close; 1]);
    if j < t.len()
        && !t[i + 1..j].contains(&open)
        && !t[i + 1..j].contains(&b'\\')
        && (j == 0 || t[j - 1] != b'\\')
    {
        return Some(j);
    }
    let mut depth = 0usize;
    let mut j = i;
    while j < t.len() {
        match t[j] {
            b'\\' if j + 1 < t.len() => j += 2,
            b if b == open => {
                depth += 1;
                j += 1;
            }
            b if b == close => {
                depth -= 1;
                if depth == 0 {
                    return Some(j);
                }
                j += 1;
            }
            _ => j += 1,
        }
    }
    None
}

/// parse `( dest [title] )` starting just past the '('; returns
/// (dest, title, index past the closing ')') as borrowed slices
fn parse_inline_tail(t: &[u8], pos: usize) -> Option<(&[u8], Option<&[u8]>, usize)> {
    let j = skip_ws(t, pos);
    let (dest, after_dest) = if t.get(j) == Some(&b')') {
        (&b""[..], j)
    } else {
        let d = refs::parse_dest(&t[j..])?;
        (d, j + d.len())
    };
    let mut title = None;
    let mut m = after_dest;
    let k = skip_ws(t, after_dest);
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

fn skip_ws(t: &[u8], mut j: usize) -> usize {
    while j < t.len() && matches!(t[j], b' ' | b'\t' | b'\n' | b'\r') {
        j += 1;
    }
    j
}

/// a quoted string `"..."`, `'...'`, `(...)` at the start of `s`;
/// returns (inner, bytes consumed)
fn parse_quoted_full(s: &[u8]) -> Option<(&[u8], usize)> {
    let close = match s.first()? {
        b'"' => b'"',
        b'\'' => b'\'',
        b'(' => b')',
        _ => return None,
    };
    let mut i = 1;
    while i < s.len() {
        match s[i] {
            b'\\' if i + 1 < s.len() => i += 2,
            b if b == close => return Some((&s[1..i], i + 1)),
            _ => i += 1,
        }
    }
    None
}

/// cmark-style URL output: decode character references, then
/// percent-encode everything outside the URL-safe set
fn encode_dest(out: &mut String, s: &[u8]) {
    let mut i = 0;
    while i < s.len() {
        if s[i] == b'&' {
            if let Some((consumed, decoded)) = try_entity(&s[i..]) {
                for &b in decoded.as_bytes() {
                    push_url_byte(out, b);
                }
                i += consumed;
                continue;
            }
        }
        push_url_byte(out, s[i]);
        i += 1;
    }
}

fn is_url_safe(b: u8) -> bool {
    b.is_ascii_alphanumeric()
        || matches!(
            b,
            b'!' | b'#' | b'$' | b'%' | b'&' | b'\'' | b'(' | b')' | b'*' | b'+'
            | b',' | b'-' | b'.' | b'/' | b':' | b';' | b'<' | b'=' | b'>' | b'?'
            | b'@' | b'_' | b'~'
        )
}

fn push_url_byte(out: &mut String, b: u8) {
    if is_url_safe(b) {
        out.push(b as char);
    } else {
        const HEX: &[u8; 16] = b"0123456789ABCDEF";
        out.push('%');
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 15) as usize] as char);
    }
}

/// code span content: line endings become spaces, everything else escaped
fn write_code_content(out: &mut String, content: &[u8]) {
    let mut start = 0;
    let mut k = simd_find(content, 0, NL);
    while k < content.len() {
        escape_html_to(&content[start..k], out, ESC_TEXT);
        out.push(' ');
        start = k + 1;
        k = simd_find(content, start, NL);
    }
    escape_html_to(&content[start..], out, ESC_TEXT);
}

fn run_len(t: &[u8], i: usize, b: u8) -> usize {
    let mut j = i;
    while j < t.len() && t[j] == b {
        j += 1;
    }
    j - i
}

/// `[A-Za-z][A-Za-z0-9.+-]{1,31}:` per the URI autolink grammar
fn has_uri_scheme(s: &[u8]) -> bool {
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

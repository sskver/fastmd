//! character reference decoding: named entities via the generated table,
//! numeric via direct parse.

// the generated table's entity values include real invisible codepoints
// (soft hyphen, word joiner, zero width space); clippy's lint would ask
// us to escape data that is byte-exact reference material
#![allow(clippy::invisible_characters)]


include!("entities_table.rs");

/// first index into NAMED_ENTITIES whose name starts with each byte value
/// (table is sorted); FIRST_IDX[c+1] - FIRST_IDX[c] = count for byte c
static FIRST_IDX: [u16; 257] = build_index();

const fn build_index() -> [u16; 257] {
    let mut tbl = [0u16; 257];
    let mut i = 0usize;
    let mut c = 0usize;
    while c < 257 {
        while i < NAMED_ENTITIES.len() && (NAMED_ENTITIES[i].0.as_bytes()[0] as usize) < c {
            i += 1;
        }
        tbl[c] = i as u16;
        c += 1;
    }
    tbl
}

/// Try to parse a character reference at the start of `s` (s[0] == '&').
/// Returns (bytes consumed, decoded text).
/// a decoded character reference: borrowed from the table, or the utf8
/// bytes of a numeric codepoint (no allocation either way)
pub(crate) enum Dec {
    Named(&'static str),
    Num([u8; 4], usize),
}

impl Dec {
    #[inline]
    pub(crate) fn bytes(&self) -> &[u8] {
        match self {
            Dec::Named(s) => s.as_bytes(),
            Dec::Num(b, n) => &b[..*n],
        }
    }
}

pub(crate) fn try_entity(s: &[u8]) -> Option<(usize, Dec)> {
    if s.len() < 3 {
        return None;
    }
    if s[1] == b'#' {
        let hex = matches!(s.get(2), Some(&b'x') | Some(&b'X'));
        let ds = if hex { 3 } else { 2 };
        let max_digits = if hex { 6 } else { 7 };
        let radix = if hex { 16 } else { 10 };
        let mut i = ds;
        let mut val: u32 = 0;
        while i < s.len() && i - ds < max_digits {
            let Some(d) = (s[i] as char).to_digit(radix) else { break };
            val = val * radix + d; // overflow impossible within digit caps
            i += 1;
        }
        if i == ds || i >= s.len() || s[i] != b';' {
            return None;
        }
        let ch = match char::from_u32(val) {
            Some(c) if c != '\0' => c,
            _ => '\u{FFFD}',
        };
        let mut buf = [0u8; 4];
        let n = ch.encode_utf8(&mut buf).len();
        Some((i + 1, Dec::Num(buf, n)))
    } else if s[1].is_ascii_alphabetic() {
        let lo = FIRST_IDX[s[1] as usize] as usize;
        let hi = FIRST_IDX[s[1] as usize + 1] as usize;
        if lo == hi {
            return None; // no entity starts with this letter
        }
        let mut i = 1;
        while i < s.len() && i < 33 && s[i].is_ascii_alphanumeric() {
            i += 1;
        }
        if i >= s.len() || s[i] != b';' {
            return None;
        }
        // SAFETY: the loop above guarantees every byte of the name is ASCII
        let name = unsafe { std::str::from_utf8_unchecked(&s[1..i]) };
        let rel = NAMED_ENTITIES[lo..hi]
            .binary_search_by(|(n, _)| n.as_bytes().cmp(name.as_bytes()))
            .ok()?;
        Some((i + 1, Dec::Named(NAMED_ENTITIES[lo + rel].1)))
    } else {
        None
    }
}

#[cfg_attr(not(feature = "hooks"), allow(dead_code))]
/// a code fence's info string the way cmark reads it: character references resolved, trimmed,
/// backslash escapes removed. the first word of this is the language
pub(crate) fn info_string(raw: &[u8]) -> String {
    let mut dec = Vec::with_capacity(raw.len());
    let mut k = 0;
    while k < raw.len() {
        if raw[k] == b'&' {
            if let Some((used, d)) = try_entity(&raw[k..]) {
                dec.extend_from_slice(d.bytes());
                k += used;
                continue;
            }
        }
        dec.push(raw[k]);
        k += 1;
    }
    let is_ws = |c: &u8| c.is_ascii_whitespace() || *c == 0x0b;
    let a = dec.iter().position(|c| !is_ws(c)).unwrap_or(dec.len());
    let z = dec.iter().rposition(|c| !is_ws(c)).map_or(a, |p| p + 1);
    let mut out = Vec::new();
    crate::refs::unescape_into(&dec[a..z], &mut out);
    String::from_utf8_lossy(&out).into_owned()
}

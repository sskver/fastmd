//! writing text out: html escaping, url encoding and the small output helpers

use super::*;

/// push a verified-UTF-8 run (slices are always split at ASCII bytes)
#[inline]
pub(super) fn push_run(out: &mut String, s: &[u8]) {
    let n = s.len();
    if n <= 32 {
        // most runs are one short line of text, where the call into memcpy
        // costs more than the copy: do it with two overlapping loads and
        // stores of the largest size that fits
        out.reserve(n);
        // SAFETY: `s` is valid UTF-8 (caller splits at ASCII) so the bytes
        // appended keep `out` valid; `reserve` made room for `n` more bytes
        // and every load and store below stays inside `s[..n]` / the new tail
        unsafe {
            let v = out.as_mut_vec();
            let len = v.len();
            let d = v.as_mut_ptr().add(len);
            let p = s.as_ptr();
            if n >= 16 {
                let a = std::ptr::read_unaligned(p as *const [u8; 16]);
                let b = std::ptr::read_unaligned(p.add(n - 16) as *const [u8; 16]);
                std::ptr::write_unaligned(d as *mut [u8; 16], a);
                std::ptr::write_unaligned(d.add(n - 16) as *mut [u8; 16], b);
            } else if n >= 8 {
                let a = std::ptr::read_unaligned(p as *const u64);
                let b = std::ptr::read_unaligned(p.add(n - 8) as *const u64);
                std::ptr::write_unaligned(d as *mut u64, a);
                std::ptr::write_unaligned(d.add(n - 8) as *mut u64, b);
            } else if n >= 4 {
                let a = std::ptr::read_unaligned(p as *const u32);
                let b = std::ptr::read_unaligned(p.add(n - 4) as *const u32);
                std::ptr::write_unaligned(d as *mut u32, a);
                std::ptr::write_unaligned(d.add(n - 4) as *mut u32, b);
            } else if n > 0 {
                *d = *p;
                *d.add(n / 2) = *p.add(n / 2);
                *d.add(n - 1) = *p.add(n - 1);
            }
            v.set_len(len + n);
        }
        return;
    }
    // SAFETY: caller guarantees s is valid UTF-8 (split at ASCII)
    out.push_str(unsafe { std::str::from_utf8_unchecked(s) });
}

// every caller passes a constant mode: the wrapper folds away and each mode
// gets its own loop with no per-byte test of it
#[inline]
pub(crate) fn escape_html_to(s: &[u8], out: &mut String, mode: Esc) {
    if mode == Esc::Entities {
        escape_html_impl::<true>(s, out)
    } else {
        escape_html_impl::<false>(s, out)
    }
}

fn escape_html_impl<const DECODE: bool>(s: &[u8], out: &mut String) {
    let mut start = 0;
    let mut i = simd_find(s, 0, ESC_SET);
    while i < s.len() {
        if DECODE && s[i] == b'&' {
            if let Some((consumed, decoded)) = try_entity(&s[i..]) {
                if start < i {
                    // SAFETY: split at ASCII '&' as above
                    push_run(out, &s[start..i]);
                }
                // decoded text is content again: HTML-special results
                // (&lt;, &amp, &#60;) must go back escaped
                let dtxt = unsafe { std::str::from_utf8_unchecked(decoded.bytes()) };
                for c in dtxt.chars() {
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
        push_run(out, &s[start..]);
    }
}

/// cmark's scan_dangerous_url: `javascript:`, `vbscript:`, `file:` and `data:`
/// (except `data:image/` png, gif, jpeg and webp), in any case
pub(super) fn is_dangerous_url(d: &[u8]) -> bool {
    // the scheme may be written with character references (`&#106;avascript:`):
    // decode the first bytes, which is all the check reads
    let mut buf = Vec::with_capacity(32);
    let mut i = 0;
    while i < d.len() && buf.len() < 32 {
        if d[i] == b'&' {
            if let Some((consumed, decoded)) = try_entity(&d[i..]) {
                buf.extend_from_slice(decoded.bytes());
                i += consumed;
                continue;
            }
        }
        buf.push(d[i]);
        i += 1;
    }
    let u = &buf[..];
    let starts = |p: &[u8]| u.len() >= p.len() && u[..p.len()].eq_ignore_ascii_case(p);
    if starts(b"javascript:") || starts(b"vbscript:") || starts(b"file:") {
        return true;
    }
    starts(b"data:")
        && !(starts(b"data:image/png")
            || starts(b"data:image/gif")
            || starts(b"data:image/jpeg")
            || starts(b"data:image/webp"))
}

/// cmark-style URL output: decode character references, then
/// percent-encode everything outside the URL-safe set
pub(crate) fn encode_dest(out: &mut String, s: &[u8]) {
    let mut i = 0;
    while i < s.len() {
        // a run of bytes that go out as they are (all ASCII), copied whole
        let st = i;
        while i < s.len() && URL_RAW[s[i] as usize] {
            i += 1;
        }
        if i > st {
            push_run(out, &s[st..i]);
        }
        if i >= s.len() {
            break;
        }
        if s[i] == b'&' {
            if let Some((consumed, decoded)) = try_entity(&s[i..]) {
                for &b in decoded.bytes() {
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

/// like encode_dest, but the bytes are taken as they are: an extended autolink
/// keeps `&amp;` as written, so its `&` is escaped like any other
pub(crate) fn encode_dest_raw(out: &mut String, s: &[u8]) {
    let mut i = 0;
    while i < s.len() {
        let st = i;
        while i < s.len() && URL_RAW[s[i] as usize] {
            i += 1;
        }
        if i > st {
            push_run(out, &s[st..i]);
        }
        if i < s.len() {
            push_url_byte(out, s[i]);
            i += 1;
        }
    }
}

/// the bytes cmark's URL encoder leaves alone. Neither pointy bracket is one of
/// them: a bare destination may hold a `>` (`[a](x>y)`, and the definition
/// `[d]:>`) and a wrapped one may hold a `<` behind a backslash (`[a](<a\<b>)`),
/// and cmark writes `%3E` and `%3C` for both
pub(super) fn is_url_safe(b: u8) -> bool {
    b.is_ascii_alphanumeric()
        || matches!(
            b,
            b'!' | b'#' | b'$' | b'%' | b'&' | b'\'' | b'(' | b')' | b'*' | b'+'
            | b',' | b'-' | b'.' | b'/' | b':' | b';' | b'=' | b'?' | b'@' | b'_'
            | b'~'
        )
}

/// bytes encode_dest copies verbatim: the URL-safe set without `&`, which has
/// its own handling (a character reference, or `&amp;`)
pub(super) static URL_RAW: [bool; 256] = {
    let mut t = [false; 256];
    let mut b = 0;
    while b < 256 {
        let c = b as u8;
        t[b] = c != b'&'
            && (c.is_ascii_alphanumeric()
                || matches!(
                    c,
                    b'!' | b'#' | b'$' | b'%' | b'\'' | b'(' | b')' | b'*' | b'+'
                    | b',' | b'-' | b'.' | b'/' | b':' | b';' | b'=' | b'?' | b'@' | b'_'
                    | b'~'
                ));
        b += 1;
    }
    t
};

pub(super) fn push_url_byte(out: &mut String, b: u8) {
    if b == b'&' {
        // a bare & in a destination is escaped (cmark does this for every
        // href/src); only character references decoded above stay raw
        out.push_str("&amp;");
    } else if is_url_safe(b) {
        out.push(b as char);
    } else {
        const HEX: &[u8; 16] = b"0123456789ABCDEF";
        out.push('%');
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 15) as usize] as char);
    }
}

/// code span content: line endings become spaces, everything else escaped.
/// one scan finds both, where a newline search with an escape per line
/// between them read every byte twice
pub(super) fn write_code_content(out: &mut String, content: &[u8]) {
    let mut start = 0;
    let mut k = simd_find(content, 0, CODE_SET);
    while k < content.len() {
        if start < k {
            // split at ASCII bytes: valid UTF-8
            push_run(out, &content[start..k]);
        }
        out.push_str(match content[k] {
            b'\n' => " ",
            b'&' => "&amp;",
            b'<' => "&lt;",
            b'>' => "&gt;",
            _ => "&quot;", // only CODE_SET bytes stop the scan
        });
        start = k + 1;
        k = simd_find(content, start, CODE_SET);
    }
    if start < content.len() {
        push_run(out, &content[start..]);
    }
}

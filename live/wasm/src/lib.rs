//! fastmd in the browser: three exports, no wasm-bindgen. JavaScript allocates an input
//! buffer with `alloc`, writes utf-8 into it, and `render` takes that buffer over, frees it,
//! and leaves the html in a static slot until the next render. `html_len` says how long it is.

use std::cell::UnsafeCell;

/// the html of the last render, kept until the next one
struct LastHtml(UnsafeCell<Vec<u8>>);

// wasm is single threaded, so sharing this across threads cannot happen
unsafe impl Sync for LastHtml {}

static LAST: LastHtml = LastHtml(UnsafeCell::new(Vec::new()));

/// A buffer of `len` bytes for the input. `alloc(0)` is allowed. Zeroed, so nothing
/// here ever reads uninitialised memory if the caller writes less than `len` bytes.
#[no_mangle]
pub extern "C" fn alloc(len: usize) -> *mut u8 {
    let mut v = vec![0u8; len];
    let ptr = v.as_mut_ptr();
    std::mem::forget(v);
    ptr
}

/// Takes the buffer from `alloc(len)` and frees it. Returns the address of the html,
/// which stays valid until the next `render`. Input that is not valid utf-8 becomes
/// U+FFFD; this never crashes on it.
#[no_mangle]
pub extern "C" fn render(ptr: *const u8, len: usize, flags: u32) -> *const u8 {
    // the buffer alloc handed out: capacity is exactly len, so from_raw_parts matches
    let input = if len == 0 {
        Vec::new()
    } else {
        unsafe { Vec::from_raw_parts(ptr as *mut u8, len, len) }
    };
    // from_utf8 checks ascii a few words at a time, from_utf8_lossy goes byte by byte: only
    // for input that is broken
    let text = String::from_utf8(input).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
    let opt = fastmd::Options {
        tables: flags & 1 != 0,
        tasklists: flags & 2 != 0,
        footnotes: flags & 4 != 0,
        autolinks: flags & 8 != 0,
        single_tilde: flags & 16 != 0,
        safe: flags & 32 != 0,
        front_matter: flags & 64 != 0,
    };
    let html = fastmd::to_html_opt(&text, &opt).into_bytes();
    // the text took the input buffer over: dropping it frees it exactly once
    drop(text);
    let last = LAST.0.get();
    unsafe {
        *last = html;
        (*last).as_ptr()
    }
}

/// The length in bytes of the last html.
#[no_mangle]
pub extern "C" fn html_len() -> usize {
    unsafe { (*LAST.0.get()).len() }
}

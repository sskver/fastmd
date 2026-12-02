//! fixed-point hooks in the html writer: a handful of places where a caller can change what is
//! written, without an event stream in between. a prototype next to `events`, to compare the two
//!
//! the writer holds the hooks as a raw pointer for the length of one `to_html_with` call, so the
//! plain `to_html` path pays one null check at each hook point

use crate::Options;

pub const HEADING: u8 = 1;
pub const LINK: u8 = 2;
pub const CODE: u8 = 4;

pub trait Hooks {
    /// which hook points this implementation uses (`HEADING`, `LINK`, `CODE`), so the writer skips
    /// the work of building arguments for the others
    fn wants(&self) -> u8 {
        HEADING | LINK | CODE
    }

    /// attributes for a heading's opening tag, from its level and its rendered inner html:
    /// ` id="intro"` and the like. None leaves the tag bare
    fn heading_attrs(&mut self, _level: u8, _inner_html: &str) -> Option<String> {
        None
    }

    /// rewrite the destination of a link or an image (after backslash escapes are removed, before
    /// it is percent-encoded)
    fn link_dest(&mut self, _dest: &mut String) {}

    /// take over a code block: write its html and return true, or return false for the default.
    /// `info` is the raw info string, empty for an indented block
    fn code_block(&mut self, _info: &str, _code: &str, _out: &mut String) -> bool {
        false
    }
}

/// convert markdown to html, calling the hooks where they apply
pub fn to_html_with<H: Hooks>(src: &str, opt: &Options, hooks: &mut H) -> String {
    let mask = hooks.wants();
    let dynh: &mut dyn Hooks = hooks;
    // SAFETY: the pointer is used only inside `convert`, while `hooks` is borrowed here
    let p: *mut (dyn Hooks + '_) = dynh;
    let p: *mut (dyn Hooks + 'static) = unsafe { std::mem::transmute(p) };
    crate::convert(src, opt, Some((p, mask)))
}

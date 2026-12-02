//! hooks into the html writer: places where a caller can change what is written, without an event
//! stream in between.
//!
//! most hooks decorate: they get a small struct for a heading, a link, an image or a table, edit it
//! (an id, an attribute, some markup before or after), and the writer renders its default tag with
//! those edits. nothing is re-implemented to add an id. text a hook may want, the plain text of a
//! heading or the alt of an image, is computed only when it asks.
//!
//! `Options::safe` is applied first and the `javascript:` check runs on the final destination, so a
//! hook cannot bring back raw html or a dangerous url.

#![cfg_attr(not(feature = "hooks"), allow(dead_code))]

use crate::Options;

/// which hook points an implementation uses. the default is all of them; an implementation that
/// leaves some unused can say so and the writer skips the work of preparing them
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Wants(u8);

impl Wants {
    pub const NONE: Wants = Wants(0);
    pub const HEADING: Wants = Wants(1);
    pub const LINK: Wants = Wants(2);
    pub const IMAGE: Wants = Wants(4);
    pub const TABLE: Wants = Wants(8);
    pub const CODE: Wants = Wants(16);
    /// raw html, block and inline
    pub const HTML: Wants = Wants(32);
    pub const ALL: Wants = Wants(63);

    pub(crate) fn has(self, other: Wants) -> bool {
        self.0 & other.0 != 0
    }
}

impl std::ops::BitOr for Wants {
    type Output = Wants;
    fn bitor(self, rhs: Wants) -> Wants {
        Wants(self.0 | rhs.0)
    }
}

pub trait Hooks {
    /// the hook points this implementation uses
    fn wants(&self) -> Wants {
        Wants::ALL
    }

    /// a heading, after its content has been rendered: add an id, classes, attributes, or markup
    /// inside the tag
    fn heading(&mut self, _h: &mut Heading<'_>) {}

    /// a link, an autolink or an extended autolink
    fn link(&mut self, _l: &mut Link<'_>) {}

    /// an image
    fn image(&mut self, _i: &mut Image<'_>) {}

    /// a table: markup to write around it
    fn table(&mut self, _t: &mut Wrap) {}

    /// a code block. write its html to `out` and return `Handled::Yes`, or return `Handled::No` for
    /// the default (what was written is then dropped)
    fn code_block(&mut self, _c: &mut CodeBlock<'_>, _out: &mut Out<'_>) -> Handled {
        Handled::No
    }

    /// a block of raw html, as the default would write it (lines with their newlines). not called
    /// in safe mode, which replaces raw html before any hook sees it
    fn html_block(&mut self, _raw: &str, _out: &mut Out<'_>) -> Handled {
        Handled::No
    }

    /// a piece of inline raw html: a tag, a comment. not called in safe mode
    fn html_inline(&mut self, _raw: &str, _out: &mut Out<'_>) -> Handled {
        Handled::No
    }
}

/// convert markdown to html, calling the hooks where they apply
pub fn to_html_with<H: Hooks>(src: &str, opt: &Options, hooks: &mut H) -> String {
    crate::convert(src, opt, Some(hooks))
}

// ----------------------------------------------------------------------
// what a hook changes
// ----------------------------------------------------------------------

#[derive(Default)]
pub(crate) struct HeadingEdit {
    pub id: Option<String>,
    pub classes: Vec<String>,
    pub attrs: Vec<(String, String)>,
    pub before: String,
    pub after: String,
    pub inner: Option<String>,
}

#[derive(Default)]
pub(crate) struct LinkEdit {
    pub dest: Option<String>,
    /// `Some(None)` removes the title
    pub title: Option<Option<String>>,
    pub attrs: Vec<(String, String)>,
    pub unwrap: bool,
}

#[derive(Default)]
pub(crate) struct ImageEdit {
    pub src: Option<String>,
    /// the whole element, instead of an `<img>`
    pub replace: Option<String>,
    pub alt: Option<String>,
    pub title: Option<Option<String>>,
    pub attrs: Vec<(String, String)>,
    pub before: String,
    pub after: String,
}

/// whether a replace hook wrote the output
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Handled {
    Yes,
    No,
}

/// where a replace hook writes its html
pub struct Out<'a>(pub(crate) &'a mut String);

impl Out<'_> {
    /// raw html, written as it is
    pub fn push_html(&mut self, html: &str) {
        self.0.push_str(html);
    }

    /// text, with `&`, `<`, `>` and `"` escaped
    pub fn push_text(&mut self, text: &str) {
        crate::escape_html_to(text.as_bytes(), self.0, crate::Esc::Raw);
    }
}

/// markup to write before and after a table
#[derive(Default)]
pub struct Wrap {
    pub(crate) before: String,
    pub(crate) after: String,
}

impl LinkEdit {
    pub(crate) fn is_noop(&self) -> bool {
        self.dest.is_none() && self.title.is_none() && self.attrs.is_empty() && !self.unwrap
    }
}

impl ImageEdit {
    pub(crate) fn is_noop(&self) -> bool {
        self.src.is_none()
            && self.alt.is_none()
            && self.replace.is_none()
            && self.title.is_none()
            && self.attrs.is_empty()
            && self.before.is_empty()
            && self.after.is_empty()
    }
}

impl Wrap {
    /// html written before the table
    pub fn before(&mut self, html: impl AsRef<str>) {
        self.before.push_str(html.as_ref());
    }

    /// html written after the table
    pub fn after(&mut self, html: impl AsRef<str>) {
        self.after.push_str(html.as_ref());
    }
}

/// an attribute name the writer will print: letters, digits and `-_:.`. anything else is dropped,
/// so a hook cannot break out of the tag through a name
fn valid_attr_name(n: &str) -> bool {
    !n.is_empty() && n.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b':' | b'.'))
}

/// ` name="value"` for each attribute, values escaped
pub(crate) fn push_attrs(out: &mut String, attrs: &[(String, String)]) {
    for (k, v) in attrs {
        if valid_attr_name(k) {
            out.push(' ');
            out.push_str(k);
            out.push_str("=\"");
            crate::escape_html_to(v.as_bytes(), out, crate::Esc::Raw);
            out.push('"');
        }
    }
}

fn add_attr(attrs: &mut Vec<(String, String)>, name: &str, value: String) {
    if valid_attr_name(name) {
        attrs.push((name.to_string(), value));
    }
}

/// character references decoded, backslash escapes already gone
fn decode(b: &[u8]) -> String {
    let mut out = String::with_capacity(b.len());
    crate::inline::push_decoded(&mut out, b);
    out
}

// ----------------------------------------------------------------------
// the contexts a hook gets
// ----------------------------------------------------------------------

pub struct Heading<'a> {
    pub(crate) level: u8,
    pub(crate) inner: &'a str,
    pub(crate) edit: &'a mut HeadingEdit,
    pub(crate) text_fn: &'a mut dyn FnMut() -> String,
    pub(crate) text: Option<String>,
}

impl Heading<'_> {
    pub fn level(&self) -> u8 {
        self.level
    }

    /// the heading's rendered content
    pub fn html(&self) -> &str {
        self.inner
    }

    /// the heading's plain text: character references decoded, markup removed, line breaks as
    /// spaces. worked out the first time it is asked for
    pub fn text(&mut self) -> &str {
        if self.text.is_none() {
            self.text = Some((self.text_fn)());
        }
        self.text.as_deref().unwrap_or("")
    }

    pub fn set_id(&mut self, id: impl Into<String>) {
        self.edit.id = Some(id.into());
    }

    pub fn add_class(&mut self, class: impl Into<String>) {
        self.edit.classes.push(class.into());
    }

    /// an attribute on the tag. `id` and `class` go to `set_id` and `add_class`
    pub fn attr(&mut self, name: &str, value: impl Into<String>) {
        match name {
            "id" => self.set_id(value),
            "class" => self.add_class(value),
            _ => add_attr(&mut self.edit.attrs, name, value.into()),
        }
    }

    /// html inside the tag, before the content
    pub fn before(&mut self, html: impl AsRef<str>) {
        self.edit.before.push_str(html.as_ref());
    }

    /// html inside the tag, after the content
    pub fn after(&mut self, html: impl AsRef<str>) {
        self.edit.after.push_str(html.as_ref());
    }

    /// replace the rendered content
    pub fn set_inner_html(&mut self, html: impl Into<String>) {
        self.edit.inner = Some(html.into());
    }
}

pub struct Link<'a> {
    pub(crate) raw_dest: &'a [u8],
    pub(crate) raw_title: Option<&'a [u8]>,
    pub(crate) autolink: bool,
    /// whether `raw_dest` still has character references to resolve
    pub(crate) decode_dest: bool,
    pub(crate) edit: &'a mut LinkEdit,
    pub(crate) text_fn: &'a mut dyn FnMut() -> String,
    pub(crate) text: Option<String>,
    pub(crate) dest_cache: Option<String>,
    pub(crate) title_cache: Option<String>,
}

impl Link<'_> {
    /// the destination, as written after backslash escapes and character references are resolved
    /// (an autolink gets its `mailto:` or `http://` prefix)
    pub fn dest(&mut self) -> &str {
        if let Some(d) = &self.edit.dest {
            return d;
        }
        if self.dest_cache.is_none() {
            self.dest_cache = Some(if self.decode_dest {
                decode(self.raw_dest)
            } else {
                String::from_utf8_lossy(self.raw_dest).into_owned()
            });
        }
        self.dest_cache.as_deref().unwrap_or("")
    }

    pub fn title(&mut self) -> Option<&str> {
        match &self.edit.title {
            Some(Some(t)) => return Some(t),
            Some(None) => return None,
            None => {}
        }
        if self.title_cache.is_none() {
            self.title_cache = self.raw_title.map(decode);
        }
        self.title_cache.as_deref()
    }

    /// the link's plain text
    pub fn text(&mut self) -> &str {
        if self.text.is_none() {
            self.text = Some((self.text_fn)());
        }
        self.text.as_deref().unwrap_or("")
    }

    /// `<http://...>` and `www.` style links
    pub fn is_autolink(&self) -> bool {
        self.autolink
    }

    /// the destination to write, percent-encoded by the writer
    pub fn set_dest(&mut self, dest: impl Into<String>) {
        self.edit.dest = Some(dest.into());
    }

    pub fn set_title(&mut self, title: impl Into<String>) {
        self.edit.title = Some(Some(title.into()));
    }

    pub fn remove_title(&mut self) {
        self.edit.title = Some(None);
    }

    pub fn attr(&mut self, name: &str, value: impl Into<String>) {
        add_attr(&mut self.edit.attrs, name, value.into());
    }

    /// write the label without the `<a>` around it
    pub fn unwrap(&mut self) {
        self.edit.unwrap = true;
    }
}

pub struct Image<'a> {
    pub(crate) raw_src: &'a [u8],
    pub(crate) raw_title: Option<&'a [u8]>,
    pub(crate) edit: &'a mut ImageEdit,
    pub(crate) text_fn: &'a mut dyn FnMut() -> String,
    pub(crate) alt: Option<String>,
    pub(crate) src_cache: Option<String>,
    pub(crate) title_cache: Option<String>,
}

impl Image<'_> {
    pub fn src(&mut self) -> &str {
        if let Some(s) = &self.edit.src {
            return s;
        }
        if self.src_cache.is_none() {
            self.src_cache = Some(decode(self.raw_src));
        }
        self.src_cache.as_deref().unwrap_or("")
    }

    /// the image description as plain text
    pub fn alt(&mut self) -> &str {
        if let Some(a) = &self.edit.alt {
            return a;
        }
        if self.alt.is_none() {
            self.alt = Some((self.text_fn)());
        }
        self.alt.as_deref().unwrap_or("")
    }

    pub fn title(&mut self) -> Option<&str> {
        match &self.edit.title {
            Some(Some(t)) => return Some(t),
            Some(None) => return None,
            None => {}
        }
        if self.title_cache.is_none() {
            self.title_cache = self.raw_title.map(decode);
        }
        self.title_cache.as_deref()
    }

    pub fn set_src(&mut self, src: impl Into<String>) {
        self.edit.src = Some(src.into());
    }

    pub fn set_alt(&mut self, alt: impl Into<String>) {
        self.edit.alt = Some(alt.into());
    }

    pub fn set_title(&mut self, title: impl Into<String>) {
        self.edit.title = Some(Some(title.into()));
    }

    pub fn remove_title(&mut self) {
        self.edit.title = Some(None);
    }

    pub fn attr(&mut self, name: &str, value: impl Into<String>) {
        add_attr(&mut self.edit.attrs, name, value.into());
    }

    /// write this html instead of the `<img>`, for a site that has its own image component. the
    /// caller escapes whatever it puts in it. `wrap` still applies around it
    pub fn replace(&mut self, html: impl Into<String>) {
        self.edit.replace = Some(html.into());
    }

    /// html written around the `<img>`, outside it
    pub fn wrap(&mut self, before: impl AsRef<str>, after: impl AsRef<str>) {
        self.edit.before.push_str(before.as_ref());
        self.edit.after.push_str(after.as_ref());
    }
}

pub struct CodeBlock<'a> {
    pub(crate) fenced: bool,
    pub(crate) info_fn: &'a mut dyn FnMut() -> String,
    pub(crate) code_fn: &'a mut dyn FnMut() -> String,
    pub(crate) default_fn: &'a mut dyn FnMut() -> String,
    pub(crate) info: Option<String>,
    pub(crate) code: Option<String>,
    pub(crate) default: Option<String>,
}

impl CodeBlock<'_> {
    pub fn is_fenced(&self) -> bool {
        self.fenced
    }

    /// the info string of a fenced block, as cmark reads it: character references resolved,
    /// backslash escapes removed, trimmed. empty for an indented block
    pub fn info(&mut self) -> &str {
        if self.info.is_none() {
            self.info = Some((self.info_fn)());
        }
        self.info.as_deref().unwrap_or("")
    }

    /// the first word of the info string: the language, as a class name has it
    pub fn lang(&mut self) -> &str {
        let info = self.info();
        info.split(|c: char| c.is_ascii_whitespace() || c == '\u{b}').next().unwrap_or("")
    }

    /// the code, one line at a time with its newline
    pub fn code(&mut self) -> &str {
        if self.code.is_none() {
            self.code = Some((self.code_fn)());
        }
        self.code.as_deref().unwrap_or("")
    }

    /// the html the converter would write for this block, to wrap or to build on
    pub fn default_html(&mut self) -> &str {
        if self.default.is_none() {
            self.default = Some((self.default_fn)());
        }
        self.default.as_deref().unwrap_or("")
    }
}

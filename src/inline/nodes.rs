//! the inline node list: node kinds, the compact node and match records, and the payload pool

// inline node tree

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Kind {
    Text,     // raw text, t[s..e]
    Esc,      // escaped single char (c)
    Delim,    // delimiter run: c, n remaining, orig run length (the
              // rule-of-three test), open/close flags. after matching, two
              // fields are scratch: an opener's `e` heads its match chain, a
              // closer's `s` caches its outermost opener (see F_SPAN)
    Code,     // code span content t[s..e]
    Html,     // raw html passthrough t[s..e]
    Autolink, // autolink inner t[s..e]
    Link,     // children are nodes[oi+1..e], payload dest/title
    Image,    // children are nodes[oi+1..e], payload dest/title
    Soft,  // soft line break
    Br,    // hard line break
    Open,  // literal '[' or '![', n = is_image
    FnRef, // resolved footnote reference: the sup markup rides in pay.dest
    Bare,  // extended autolink t[s..e], taken raw; c = 1: www (emails are linked in emit_run)
}

/// one resolved emphasis pair: the closer node index and which wrapper to emit
/// (0=em, 1=strong, 2=del). matches are recorded inner-first in closer order
/// and are always properly nested, so each container range owns a contiguous
/// block of the array: a link's child range sits between its own matches
/// (see process_emphasis).
#[derive(Clone, Copy)]
pub(crate) struct M {
    pub(super) ci: u32, // the opener needs no field: this entry is hung on it in nodes[oi].e
    pub(super) tag: u8,
    /// previous entry in the opener's chain (nodes[oi].e is the head).
    /// matches are recorded inner-first, so the chain walks outer-first,
    /// which is exactly the order the open tags must be emitted in
    pub(super) next: u32,
}

pub(super) const NO_NEXT: u32 = u32::MAX;

/// compact inline node: 32 bytes; the payload (dest/title) is boxed only for
/// links and images, so text and delimiter runs allocate nothing. the array is
/// append-only: resolving a link turns its opener node in place into the
/// Link/Image node (children stay put, `e` records where they end), and
/// emphasis matches never move nodes at all.
pub(crate) struct N {
    pub(super) k: Kind,
    pub(super) c: u8,
    pub(super) flags: u8, // bit0 open, bit1 close, bit2 active, bit3 after
    pub(super) s: u32,
    pub(super) e: u32, // Link/Image: index one past the last child node
    pub(super) n: u32,
    pub(super) orig: u32,
    pub(super) pay: Option<Box<Pay>>,
}

pub(crate) struct Pay {
    pub(super) dest: Vec<u8>,
    pub(super) title: Option<Vec<u8>>,
}

pub(super) const F_OPEN: u8 = 1;

pub(super) const F_CLOSE: u8 = 2;

pub(super) const F_ACTIVE: u8 = 4;

pub(super) const F_AFTER: u8 = 8;

/// set on a closer node once it has matched: `s` then holds the
/// outermost (smallest) opener index it matched, so captured-range
/// searches hop over the pair in O(1)
pub(super) const F_SPAN: u8 = 16;

/// a `~` delimiter that stands for one tilde rather than a pair (one-tilde strikethrough)
pub(super) const F_ONE: u8 = 32;

/// a `~` delimiter under cmark-gfm's rules: only a run of the same length pairs with it,
/// and a pair that does not match drops every delimiter between and including them
pub(super) const F_STRICT: u8 = 64;

/// set on the closer of such a pair: every delimiter from the opener in `s` to it is dropped, and a
/// later search hops over them all as it does over a matched pair (F_SPAN), without there being one
pub(super) const F_DROP: u8 = 128;

// no "inside a resolved link" flag: the child-range hop is what keeps a
// closer from reaching into a link, and a pass that marked every delimiter in
// the tail per link made nested images quadratic

impl N {
    pub(super) fn new(k: Kind, s: usize, e: usize) -> N {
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
    pub(super) fn open(&self) -> bool {
        self.flags & F_OPEN != 0
    }
    #[inline]
    pub(super) fn close(&self) -> bool {
        self.flags & F_CLOSE != 0
    }
    #[inline]
    pub(super) fn active(&self) -> bool {
        self.flags & F_ACTIVE != 0
    }
    #[inline]
    pub(super) fn after(&self) -> bool {
        self.flags & F_AFTER != 0
    }
    #[inline]
    pub(super) fn set_open(&mut self, v: bool) {
        self.flags = (self.flags & !F_OPEN) | v as u8;
    }
    #[inline]
    pub(super) fn set_close(&mut self, v: bool) {
        self.flags = (self.flags & !F_CLOSE) | ((v as u8) << 1);
    }
    #[inline]
    pub(super) fn set_active(&mut self, v: bool) {
        self.flags = (self.flags & !F_ACTIVE) | ((v as u8) << 2);
    }
    #[inline]
    pub(super) fn set_after(&mut self, v: bool) {
        self.flags = (self.flags & !F_AFTER) | ((v as u8) << 3);
    }
    /// grab a Pay box, recycling one from the pool when possible so the
    /// inner Vecs keep their capacity across paragraphs
    #[inline]
    #[allow(clippy::vec_box)] // the pool recycles the boxes themselves
    pub(super) fn new_pay(pool: &mut Vec<Box<Pay>>) -> Box<Pay> {
        match pool.pop() {
            Some(p) => {
                let mut p = p;
                p.dest.clear();
                p.title = None;
                p
            }
            None => Box::new(Pay { dest: Vec::new(), title: None }),
        }
    }
}

/// return every Pay box in the node range (a link's children) to the pool. one
/// flat walk with an explicit stack of resume points: the recursive form used a
/// call frame per nesting level, and a stack overflow is not a panic and cannot
/// be caught. the walk is outer-first now, and the pool is a capacity cache
/// rather than a queue, so nothing reads that back
#[allow(clippy::vec_box)] // the pool recycles the boxes themselves
pub(super) fn recycle(
    nodes: &mut [N],
    lo: usize,
    hi: usize,
    pool: &mut Vec<Box<Pay>>,
    stack: &mut Vec<(usize, usize)>,
) {
    // (index to resume at, end of the enclosing range). the walk drains this
    // on the way out, so it is empty on entry and on exit and one buffer can
    // be reused across every image of a document
    stack.clear();
    let (mut i, mut hi) = (lo, hi);
    loop {
        while i < hi {
            if nodes[i].k == Kind::FnRef {
                // footnote refs carry their markup in a pool box too
                if let Some(mut p) = nodes[i].pay.take() {
                    p.dest.clear();
                    pool.push(p);
                }
                i += 1;
                continue;
            }
            if matches!(nodes[i].k, Kind::Link | Kind::Image) {
                let ce = nodes[i].e as usize;
                if let Some(mut p) = nodes[i].pay.take() {
                    p.dest.clear();
                    p.title = None;
                    pool.push(p);
                    // descend into the children, resuming at `ce` past them
                    stack.push((ce, hi));
                    i += 1;
                    hi = ce;
                    continue;
                }
                i = ce; // no payload left here: its children were emitted
                continue;
            }
            i += 1;
        }
        match stack.pop() {
            Some((ni, nhi)) => {
                i = ni;
                hi = nhi;
            }
            None => return,
        }
    }
}

/// a node that is plain text once rendered, with no tag at it: a delimiter run
/// that matched nothing counts, one with a pair does not
pub(super) fn is_run_node(nd: &N) -> bool {
    match nd.k {
        Kind::Text | Kind::Esc | Kind::Open => true,
        Kind::Delim => nd.flags & F_SPAN == 0 && nd.e == NO_NEXT,
        _ => false,
    }
}

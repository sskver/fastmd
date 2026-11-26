# fastmd

Fast pragmatic markdown to html converter in Rust. 100% CommonMark 0.31.2
spec conformance (652/652 examples, compared byte-exact against the
official expected outputs), zero dependencies in the core crate.

## design

two stages, no AST:

- a line based block scanner dispatches each line to a handler (code,
  heading, quote, list, html block, reference definition, paragraph) and
  writes block markup straight into one output String
- an inline pass per text span: SSE2 scans jump between interesting bytes,
  a delimiter stack resolves emphasis, a bracket stack resolves links,
  then nodes emit directly into the output. the node array is append-only:
  a resolved link turns its opener node in place into the link (its
  children stay where they are), and emphasis matches never move nodes at
  all, so no input shape can make the converter quadratic by splicing

containers recurse through reused scratch buffers. per document the
steady-state allocations are: the output String, the input copy when it
contains `\r`, NUL or the marker bytes (see limits), the reference map
when the document has link definitions, and growth of the reused buffers;
link payloads (dest/title) come from a pool that recycles its boxes, and
text runs, delimiter runs and emphasis matches allocate nothing.

## usage

```rust
let html = fastmd::to_html("# hello **world**");

// strip `---` yaml front matter like static site generators expect:
let html = fastmd::to_html_opt(src, &fastmd::Options { front_matter: true });
```

or the CLI: `fastmd file.md > out.html` (reads stdin with no argument).

### output policy

- raw author HTML is passed through unescaped. this is cmark's `--unsafe`
  mode; cmark's own default (safe mode, since 0.29) replaces raw HTML with
  `<!-- raw HTML omitted -->` and blanks `javascript:`/`vbscript:`/`file:`
  and `data:` hrefs. fastmd has no safe mode and does not filter url
  schemes: a document that mixes untrusted `javascript:` links with a
  browser is not a static site build.
- everything markdown *generates* is escaped: text, code, titles, info
  strings, alt text (raw HTML inside alt is escaped into the attribute,
  exactly like cmark 0.31.2's render_plain), and `&` in every href/src
  (cmark escapes it too). quotes in destinations are percent-encoded, so
  generated markup can never break out of the attribute or element it
  lands in.
- NUL becomes U+FFFD (spec 2.3 insecure characters); CRLF and lone CR
  line endings normalize to LF.
- `~~strikethrough~~` (a GFM extension, not CommonMark) is always on.
  unmatched `~~` stays literal.

### limits

deliberate bounds that turn adversarial inputs into degraded output
instead of a crash:

- recursion depth 1000 (`MAX_DEPTH`) for block containers and inline
  link/emphasis nesting. past it, blockquote/list markers become paragraph
  text, deep links render unwrapped and deep images get an empty alt.
  cmark itself nests arbitrarily (its C frames are tiny); our blocks()
  frame is ~450 bytes, so 1000 levels stay under 0.5 MB of stack on any
  thread.
- link labels are capped at 1000 bytes, the same limit cmark enforces
  (MAX_LINK_LABEL_LENGTH); a longer label never matches a definition.
- byte offsets inside the inline pass are `u32`, so a single inline span
  (paragraph text, list item content) must stay under 4 GiB. documents
  over 4 GiB are not supported.

### unsafe code

the crate is not `forbid(unsafe)`; there are ten sites, each local and
audited:

- `lib.rs`: one `transmute` extending the input's lifetime to `'static`
  for the lazy reference scan (the borrow checker cannot express that the
  doc outlives the converter without it)
- `from_utf8_unchecked` in `inline.rs` (x4), `html.rs` and `entities.rs`:
  every slice is split at ASCII boundary bytes, so the UTF-8 invariant
  holds by construction
- SSE2 intrinsics in `inline.rs` (x5, three scan helpers): baseline
  x86-64, no runtime detection needed

## testing

```sh
cargo test --release          # unit + safety + spec + real-post difftests
```

- tests/spec.rs runs every example from the official 0.31.2 spec (the
  corpus file is the test suite), byte-exact modulo a trailing newline
- tests/safety.rs pins the escaping guarantees and the scheme policy
- tests/posts.rs diffs our output against pulldown-cmark on real blog
  posts (corpus/posts); pulldown runs with Options::all() minus smart
  punctuation and YAML metadata, so tables/footnotes/etc. are live there
- src/lib.rs unit tests cover the review regressions directly: non-ASCII
  through the fast paths, CRLF, NUL, strikethrough counts, marker
  collisions, parenthesized titles, hard-break spaces, definitions hidden
  in html blocks, a deterministic 20k-case byte fuzz, and the
  pathological inputs below with a termination bound

## speed

`cargo bench` (criterion, vs pulldown-cmark 0.13, default options;
`taskset -c 2-5` on a Ryzen 7 7800X3D; expect a few percent of machine
drift between sessions):

| corpus        | fastmd | pulldown-cmark | speedup |
|---------------|--------|----------------|---------|
| spec (205 KB) | ~525us | ~560us         | 1.07x   |
| readme (3 KB) | ~4.4us | ~7.4us         | 1.67x   |
| posts (44 KB) | ~30us  | ~57us          | 1.9x    |

the spec corpus is the adversarial worst case (entity dense, reference
dense, html block dense); real world documents run closer to 2x.

pathological shapes are where the no-splice design pays off (release,
`examples/patho.rs`; "before" is the pre-arena build round 1 reviewed,
"after" is HEAD):

| input                    | before | after | pulldown |
|--------------------------|--------|-------|----------|
| `"- " * 4000 + "a"`      | 6.55s  | 12ms  | 0.4ms    |
| `"*a* " * 50000`         | 5.44s  | 5ms   | 9ms      |
| `"*a" * 50000`           | 1.39s  | 1.6ms | 2.4ms    |
| `"[" + "][[" * 50k`      | 2.03s  | 31ms  | 5ms      |
| `"[](" * 50000`          | 2.43s  | 1.3ms | 6ms      |
| `"<http://" * 50000`     | 4.05s  | 0.8ms | 3ms      |
| `"a <!-- " * 50000`      | 15.3s  | 1.5ms | 3ms      |
| `"a <?" * 50000`         | 8.3s   | 0.6ms | 3ms      |
| `"a <![CDATA[" * 12500`  | 1.4s   | 1.5s  | 1.5ms    |
| badge flood n=8000       | 0.15s* | 0.5s  | 1.7ms    |
| 800-level indented list  | -      | 0.38s | 2.6ms    |
| 800x800 marker list      | -      | 1.0s  | 1.9ms    |
| 20k nested `>`           | stack overflow | 60ms | (nests fine) |

*the badge flood (`"*[_a" * n + "_](u)*" * n`) was faster before the
arena work but overflowed the stack by n=20000; HEAD is 3.4s -> 0.5s
within the round and still grows superlinearly.

known remaining superlinear shapes, honestly: unclosed `<![CDATA[`
floods (the cross-line `]]>` scan is amortized but not linear), the
badge flood, and deep nested lists (linear x container-depth, worst
when the input is a repetition of one deep prefix line). none abort the
process any more; all are pinned by `shapes_scale_linearly` in the unit
tests so they cannot regress silently.

for another ~14% across the board, build with profile guided
optimization: `scripts/pgo.sh` (needs llvm-profdata matching
`rustc --version --verbose`'s LLVM).

### why not AVX2/AVX-512?

measured on a Ryzen 7 7800X3D (Zen 4, full AVX-512):

| simd_find variant          | spec   | posts  |
|----------------------------|--------|--------|
| SSE2, hand written (shipped) | 512us | 27.5us |
| AVX2 (`-Ctarget-cpu=x86-64-v3`) | 533us | 28.3us |
| AVX-512 (`-Ctarget-cpu=znver4`) | 519us | 25.7us |
| AVX-512 runtime dispatch   | 566us | 31.8us |

to reproduce the last row (that variant was reverted, never committed):
add a `#[target_feature(enable = "avx512f,avx512bw")] unsafe fn
avx512_find<const N>(s, &mut i, &[u8; N]) -> bool` that loops 64-byte
blocks with `_mm512_cmpeq_epi8_mask` OR-ed into a `__mmask64`, call it
from `simd_find` behind `n - i >= 64 &&
is_x86_feature_detected!("avx512bw")`, keep the SSE2 loop as the tail.
all rows: `taskset -c 2-5 cargo bench` (medians), plain build except the
`-Ctarget-cpu` rows.

the scans are not instruction bound: most slices are under 64 bytes
(paragraph text, individual lines), so a 64-byte block loop rarely runs
more than once, while the per call cost goes up (zmm splat setup, feature
check, and a `#[target_feature]` function that cannot inline into the
caller). the remaining work per hit byte is branches and small copies,
which no vector width helps. SSE2 is the x86-64 baseline, so the shipped
path needs no runtime detection at all and stays portable; on machines
where `-Ctarget-cpu=native` is acceptable it buys a few percent on real
world documents and costs the same on the spec corpus.

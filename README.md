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
when the document has link definitions, one small child-range list per
`process_emphasis` level, and growth of the reused buffers; link
payloads (dest/title) come from a pool that recycles its boxes, and text
runs, delimiter runs and emphasis matches allocate nothing.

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
  thread. that is the release build: a debug build's frames are several
  times larger, which is why the deep-nesting unit test runs its cases on
  a thread with a 64 MB stack.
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
- SSE2 intrinsics in `inline.rs` (x3, three scan helpers): baseline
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
  collisions, parenthesized titles, hard-break spaces and tabs, raw-HTML
  terminators (before the opener, after it, on a later line, in a second
  span), definitions hidden in html blocks, definitions inside list
  items, forward references at any list depth, emphasis pairs that must
  not cross an already-matched pair, a deterministic 20k-case byte fuzz,
  a 4k-case raw-HTML token fuzz (the construct-sized shapes single
  characters never assemble), the pathological inputs below with a
  termination bound, and `shapes_scale_linearly`, which generates each
  shape at n and at 2n, times both with best-of-N, and compares the
  growth against a per-shape cap
- against the reference `cmark 0.31.2 --unsafe`: every corpus file is
  byte-identical, the spec suite is 652/652, and a differential fuzz over
  6,000 generated documents (random characters, raw-HTML tokens,
  block-structured soup, emphasis shapes) agrees on 91-99% of inputs
  depending on the generator, with no panics and no timeouts, and every
  one of those inputs that the round-3 build got right it still gets
  right. what is
  left is adversarial rather than common: definitions written on lazy
  continuation lines, a tab right after a list marker (the one that shows
  up as `  - \ta\nb` absorbing the next line into the item), blank-line
  interactions inside nested containers

## speed

`cargo bench` (criterion, vs pulldown-cmark 0.13, default options;
`taskset -c 2-5` on a Ryzen 7 7800X3D; expect a few percent of machine
drift between sessions):

| corpus        | fastmd | pulldown-cmark | speedup |
|---------------|--------|----------------|---------|
| spec (205 KB) | ~560us | ~607us         | 1.08x   |
| readme (3 KB) | ~4.7us | ~8.2us         | 1.76x   |
| posts (44 KB) | ~32us  | ~66us          | 2.08x   |

the spec corpus is the adversarial worst case (entity dense, reference
dense, html block dense); real world documents run closer to 2x. the
round-3 work itself is neutral on these: measured against `7455c87` in
one session with `cargo run --release --example ab`, the three corpora
land within 1% (spec 570us vs 567us, posts 58.9us vs 58.6us, readme
10.99us vs 10.91us).

pathological shapes are where the no-splice design pays off. every column
is the same machine and the same harness, `cargo run --release --example
patho` (converted in process, best of 3, pulldown-cmark 0.13 timed the
same way in the same run). `02642c2` is the build round 1 reviewed,
`e9e8d13` round 2, `7455c87` round 3, `HEAD` is now:

| input                   | 02642c2 | e9e8d13 | 7455c87 | HEAD  | pulldown   |
|-------------------------|---------|---------|---------|-------|------------|
| `"- " * 4000 + "a"`     | 6.80s   | 12ms    | 13ms    | 13ms  | 0.3ms      |
| `"*a* " * 50000`        | 5.79s   | 4.8ms   | 4.9ms   | 4.7ms | 8.7ms      |
| `"*a" * 50000`          | 1.44s   | 1.7ms   | 1.7ms   | 1.6ms | 2.4ms      |
| `"[" + "][[" * 50k`     | 2.35s   | 32ms    | 32ms    | 31ms  | 4.8ms      |
| `"[](" * 50000`         | 3.47s   | 1.4ms   | 1.6ms   | 1.4ms | 6.3ms      |
| `"<http://" * 50000`    | 4.38s   | 0.8ms   | 0.9ms   | 0.9ms | 3.2ms      |
| `"a <!-- " * 50000`     | 16.2s   | 14.4s   | 1.3ms   | 1.4ms | 3.2ms      |
| `"a <?" * 50000`        | 9.4s    | 9.4s    | 0.6ms   | 0.9ms | 2.7ms      |
| `"a <![CDATA[" * 12500` | 1.61s   | 1.45s   | 1.79s   | 0.8ms | 1.5ms      |
| `"a <!X " * 50000`      | 14.1s   | 12.3s   | 400ms   | 1.0ms | 2.6ms      |
| badge flood n=8000      | 131ms   | 472ms   | 594ms   | 532ms | 1.7ms      |
| 800-level indented list | 445ms   | 359ms   | 357ms   | 405ms | 2.8ms      |
| 800x800 marker list     | 1.20s   | 1.03s   | 1.01s   | 1.25s | 1.9ms      |
| `")\````" * 26664`      | 1.20s   | 1.18s   | 1.28s   | 1.29s | 1.7ms      |
| `"**"*n+"a"+"`**"*n`    | 75ms    | 70ms    | 136ms   | 87ms  | 1.8ms      |
| 20k nested `>`          | overflow| 48ms    | 51ms    | 55ms  | nests fine |

the `02642c2` column and the last row come from running those binaries
over the same generated files rather than through `patho`, so they carry
about a millisecond of process start-up the in-process columns do not;
everything else is one table from one run per build.

what the columns say, plainly:

- the four raw-HTML floods are linear now. comment and PI were fixed in
  round 3; `<![CDATA[` and the `<!X` declaration were still quadratic at
  `7455c87` (1.79s and 400ms) and are 0.8ms and 1.0ms now.
  `shapes_scale_linearly` measures 1.9-2.0x growth for a 2x input on all
  four.
- the badge flood (`"*[_a" * n + "_](u)*" * n`) was never fixed. the
  round-2 arena work made it *slower* (131ms -> 472ms) and it has stayed
  there; round 3's "3.4s -> 0.5s" compared n=20000 against n=8000, and at
  the same n there is no gain.
- deep nested lists are unchanged across all four rounds: the 800-level
  indented list has been 0.36-0.45s the whole way, and round 2's
  "1.7s -> 0.38s" measured the 800x800 marker list, which is ~1.1s.
- the last two rows are shapes round 3 found by sweeping 600 patterns;
  they were quadratic at `02642c2` as well.

known remaining superlinear shapes, honestly: the badge flood and the
escaped-backtick flood (quadratic in n), the odd-length `**`/backtick
flood (quadratic once past the depth cap), and deep nested lists (cost
grows with size x container depth, worst when the input is a repetition
of one deep prefix line). none aborts the process any more. the first
two and the list shapes are pinned by `shapes_scale_linearly` with a
per-shape growth cap; the `**`/backtick shape is pinned by
`pathological_inputs_terminate` instead, because its cost switches on at
a threshold rather than scaling smoothly, so a ratio test across that
threshold would measure nothing.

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

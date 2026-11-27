<p align="center"><img src="logo/logo.svg" width="128" alt="fastmd logo"></p>

# fastmd

Fast pragmatic markdown to html converter in Rust. CommonMark 0.31.2: all
652 spec examples pass byte-exact, output is byte-identical to the
reference `cmark --unsafe` on the whole corpus, zero dependencies in the
core crate.

```
                      fastmd   pulldown-cmark   md4c    cmark (C)   comrak
posts  (44 KB)         ~24us        ~55us          -         -          -
spec   (205 KB)       ~465us       ~555us          -         -          -
posts  x60 (2.6 MB)    6.1ms          -          8.1ms     14.5ms     16.2ms
spec   x60 (12 MB)     39ms           -          53ms      111ms      436ms
```

(see [speed](#speed) for how these were measured; md4c is lenient and not
strictly CommonMark.)

## usage

```rust
let html = fastmd::to_html("# hello **world**");

// strip `---` yaml front matter like static site generators expect:
let html = fastmd::to_html_opt(src, &fastmd::Options { front_matter: true, ..Default::default() });

// GFM pipe tables and task lists (off by default, the default is plain CommonMark):
let html = fastmd::to_html_opt(src, &fastmd::Options { tables: true, tasklists: true, ..Default::default() });

// safe output for untrusted input (see "output policy"):
let html = fastmd::to_html_opt(src, &fastmd::Options { safe: true, ..Default::default() });
```

or the CLI: `fastmd file.md > out.html` (reads stdin with no argument;
`--gfm` turns the GFM extensions on, `--safe` turns on safe output).

`nix build` builds the CLI, `nix develop` gives a shell with the toolchain.

### GFM extensions

`--gfm` (or `Options::tables` and `Options::tasklists`) adds two extensions,
rendered like cmark-gfm 0.29:

- pipe tables: `<th align="...">`, short rows padded, long rows cut, `\|` for a
  pipe in a cell, a table ends at a blank line or the next block
- task lists: `- [ ]` and `- [x]` items get a disabled checkbox. cmark-gfm's
  quirks are followed on purpose: a box is "checked" if the item's first line
  contains `[x]` anywhere, nothing after the box makes the item behave like an
  empty one, and an item that opens on the same line as another marker, or sits
  in a blockquote, gets no box

`review/fuzzgfm.sh` compares both with cmark-gfm on generated inputs: 99.97%
agreement on 24000 (inputs where plain fastmd already differs from plain
cmark-gfm because that is the older 0.29 spec are skipped). the known
differences are a table header that is itself a lazy continuation line and a
few exotic blank-checkbox combinations. strikethrough was always on;
footnotes are not implemented.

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

three scans are bounded the same way, because "nothing moves" is only one
of the ways a shape goes quadratic: a link destination stops after 32
unmatched `(` (the bound cmark uses, and the spec permits: "implementations
may impose limits on parentheses nesting"), an autolink candidate dies at
the next `<` (neither autolink form may contain one), and a resolved link
deactivates earlier link openers from a watermark instead of from the
bottom of the stack.

containers recurse through reused scratch buffers. per document the
steady-state allocations are the output String, the input copy when it
contains `\r`, NUL or the marker bytes, the reference map when the
document has link definitions, and growth of the reused buffers; link
payloads (dest/title) come from a pool that recycles its boxes, and text
runs, delimiter runs and emphasis matches allocate nothing.

reference definitions can come after their use, so the first reference the
block stage cannot resolve triggers a dry run of the block parser over the
rest of the document with the inline work switched off (and the output of
code and html blocks skipped). it uses the same code as the real pass, so
the definitions it finds are exactly the ones the real pass would consume;
an earlier version re-read the block structure with a separate heuristic
scan, which was where most review bugs lived. documents whose references
all come after their definitions never pay for the dry run.

## output policy

- by default raw author HTML is passed through unescaped and url schemes are
  not filtered. this is cmark's `--unsafe` mode.
- `Options::safe` / `--safe` is cmark's default safe mode: raw HTML (block and
  inline) becomes `<!-- raw HTML omitted -->`, and a link, image or autolink
  whose destination starts with `javascript:`, `vbscript:` or `file:`, or with
  `data:` other than a png, gif, jpeg or webp image, gets an empty one (the
  scheme is checked after character references are decoded, in any case).
  the differential fuzz agrees with cmark's default output as well as it does
  with `--unsafe` (the 13 of 4000 `seed51-html` inputs that differ only there
  are the accepted comment quirks, which print the same bytes unsafe but
  show as omitted-HTML comments here). **safe mode is not a sanitizer**: it
  keeps markup you did not write out of the page, and nothing else. for
  untrusted input that must be locked down further, still run the output
  through one.
- everything markdown *generates* is escaped: text, code, titles, info
  strings, alt text, and `&` in every href/src (cmark escapes it too).
  quotes and pointy brackets in destinations are percent-encoded, so
  generated markup can never break out of the attribute or element it
  lands in.
- NUL becomes U+FFFD (spec 2.3 insecure characters); CRLF and lone CR
  line endings normalize to LF.
- `~~strikethrough~~` (a GFM extension, not CommonMark) is always on.
  unmatched `~~` stays literal. cmark 0.31.2 has no strikethrough, so every
  `~~` case in the differential fuzz counts as a difference by
  construction.

## limits

deliberate bounds that turn adversarial inputs into degraded output
instead of a crash:

- recursion depth 1000 (`MAX_DEPTH`) for **block** containers: past it,
  blockquote and list markers become paragraph text (a 1001-deep `>` chain
  is where we and cmark part company).
- **no inline input needs stack.** the walk over a link's payloads is
  iterative with an explicit resume stack, and every recursion left in the
  crate is bounded by `MAX_DEPTH`. a 400000-level image chain converts on
  a 64 KB stack; the worst case the caps allow (1000 quote levels with a
  1000-level inline chain inside) needs about 1.3 MB of release-build
  stack. a stack overflow is not a panic and cannot be caught, which is why
  this is pinned by a test.
- inline nesting matches cmark byte for byte at 20000, 40000 and 100000
  levels of image and link depth. the one place the inline cap bites:
  delimiters *inside* a chain deeper than 1000 stay literal, where cmark
  resolves them.
- link labels are capped at 1000 bytes, the same limit cmark enforces.
- byte offsets inside the inline pass are `u32`, so a single inline span
  (paragraph text, list item content) must stay under 4 GiB.

## correctness

- `tests/spec.rs` runs every example of the official 0.31.2 spec (652/652).
- `tests/safety.rs` pins the escaping guarantees and the url policy;
  `tests/posts.rs` diffs the output against pulldown-cmark on real blog
  posts; `src/tests.rs` holds the unit regressions, a 20k-case byte fuzz, a
  raw-HTML token fuzz and the `shapes_scale_linearly` timing guard.
- against `cmark 0.31.2 --unsafe`: every corpus file is byte-identical. a
  differential fuzz over 44,000 generated documents (`review/fuzz.sh`)
  agrees on 99.3-99.9% of inputs on the standard generators, 98.9% on
  forward references and 95.0% on raw HTML, with no panics and no
  timeouts. about 30 of the 36 distinct raw-HTML disagreements are cmark
  quirks that contradict the spec text (`<!----->`, `<!--<!x>`, `<???>`).
- the review kit in `review/` is what the numbers above come from: 293
  golden cases (every minimized reproducer found so far, none still
  known open), the differential fuzz, the pathological shapes, and a guard that
  proves a comment-only edit changed no code. see `review/README.md`.

known differences, all rare: an empty ordered item followed by a tab-indented
`1.` (cmark makes it code); a definition as the first content of an empty
item; a literal 0x01 byte in the input can collide with the internal
lazy-line marker. the history of what review rounds found and fixed is in
`REVIEW.md`.

## speed

`cargo bench` compares fastmd with pulldown-cmark 0.13 (criterion, default
options, `taskset -c 2-5` on a Ryzen 7 7800X3D with nothing else running,
three runs within 0.5% of each other; expect more drift on a busy machine):

| corpus        | fastmd | pulldown-cmark | speedup |
|---------------|--------|----------------|---------|
| spec (205 KB) | ~465us | ~555us         | 1.2x    |
| readme (3 KB) | ~4.0us | ~7.3us         | 1.8x    |
| posts (44 KB) | ~24us  | ~55us          | 2.3x    |

the spec corpus is the worst case: entity dense, reference dense, html
block dense. ordinary prose runs closer to 2.3x. the command line numbers
in the table at the top are the corpus repeated 60 times through each
tool's CLI (process start and I/O included, best of 5).

where the time goes (`perf`, in-process): inline scanning, html escaping,
block dispatch and output copies each take 10-25%, with no single hot
spot. the work that paid off was the byte scans, not wider vectors: the
SSE2 tail load, an OR tree over the needle compares with two blocks per
iteration, fewer whole-document passes in `to_html`, run-based url encoding
and inline copies for short text runs.

for another 10-20% on the spec and readme corpora, build with profile
guided optimization: `scripts/pgo.sh` (needs an `llvm-profdata` matching
`rustc --version --verbose`'s LLVM; `nix shell nixpkgs#llvmPackages_23.llvm`
for rustc 1.99).

### why not AVX2/AVX-512?

measured earlier on the same machine (Zen 4, full AVX-512):

| simd_find variant              | spec   | posts  |
|--------------------------------|--------|--------|
| SSE2, hand written (shipped)   | 512us  | 27.5us |
| AVX2 (`-Ctarget-cpu=x86-64-v3`)| 533us  | 28.3us |
| AVX-512 (`-Ctarget-cpu=znver4`)| 519us  | 25.7us |
| AVX-512 runtime dispatch       | 566us  | 31.8us |

most slices are under 64 bytes (paragraph text, individual lines), so a
wide block loop rarely runs more than once while the per-call cost goes
up. `-Ctarget-cpu=native` is equal or slightly slower here. SSE2 is the
x86-64 baseline, so the shipped path needs no runtime detection and stays
portable (a scalar fallback exists for other targets).

### pathological inputs

`cargo run --release --example patho` times each shape at n and 2n
(best of 3). all but four of the 41 shapes in that table grow linearly
(1.9-2.3x for 2x input):

| shape                   | growth for 2x input | note                          |
|-------------------------|---------------------|-------------------------------|
| quote-list star         | 4.1x                | quadratic, 87 KB takes 38 ms  |
| escaped backtick flood  | 4.0x                | quadratic, 35 KB takes 73 ms  |
| indented list depth     | 7.6x                | cost grows with size x depth  |
| marker list width       | 15x                 | 625 KB takes 84 ms            |

nothing aborts the process, and every shape above is pinned by
`shapes_scale_linearly`, which caps each shape's growth and puts an
absolute time on it, scaled by a machine reference that runs no fastmd
code. a size cap and a timeout are still sensible for untrusted input.

## unsafe code

the crate is not `forbid(unsafe)`; there are eleven sites, each local:

- `from_utf8_unchecked` in `inline.rs` (x4), `html.rs` and `entities.rs`:
  every slice is split at an ASCII boundary byte, so the UTF-8 invariant
  holds by construction.
- SSE2 intrinsics in the byte-scan helpers of `inline.rs` (`simd_find`,
  `simd_find_not`, `simd_find_stop` and the control-byte probe). all but
  `simd_find_stop` have an exhaustive boundary test against the obvious
  byte loop.
- one raw small copy in `push_run` (overlapping loads and stores for runs
  up to 32 bytes), tested at every length.

## development

```sh
nix develop                    # cargo, clippy, rustfmt, cmark 0.31.2, python3
cargo test --release           # unit + safety + spec + real-post difftests
cargo clippy --release --all-targets
review/run_cases.sh            # golden cases against cmark
FUZZ_N=4000 review/fuzz.sh <base-commit>   # differential fuzz, lists inputs newly wrong
review/patho.sh                # slow and crashing shapes
cargo bench --bench convert    # vs pulldown-cmark
scripts/bench.sh cargo bench --bench convert   # same, on quiet cores (see below)
```

`scripts/bench.sh <command>` pins the command to cores 2-5 (`BENCH_CPUS` to
change), moves all your other threads off those cores and their SMT
siblings while it runs, pauses baloo, and restores everything on exit. no
root needed. with a browser and a chat client open it reproduces the
numbers of a fully idle machine to within 1-3%.

a change is ready when clippy is clean, the tests and the kit pass, the
fuzz has 0 newly wrong inputs and 0 panics, and (for a speed change) an
interleaved A/B of a few runs per side shows the gain outside the noise.

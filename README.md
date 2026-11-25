# fastmd

Fast pragmatic markdown to html converter in Rust. 100% CommonMark 0.31.2
spec conformance (652/652 examples), no unsafe parsing shortcuts, zero
dependencies in the core crate.

## design

two stages, no AST:

- a line based block scanner dispatches each line to a handler (code,
  heading, quote, list, html block, reference definition, paragraph) and
  writes block markup straight into one output String
- an inline pass per text span: SSE2 scans jump between interesting bytes,
  a delimiter stack resolves emphasis, a bracket stack resolves links,
  then nodes emit directly into the output

containers recurse through reused scratch buffers, so the only allocations
per document are the output string and the (pooled) link payloads.

## usage

```rust
let html = fastmd::to_html("# hello **world**");

// strip `---` yaml front matter like static site generators expect:
let html = fastmd::to_html_opt(src, &fastmd::Options { front_matter: true });
```

or the CLI: `fastmd file.md > out.html` (reads stdin with no argument).

raw author HTML is passed through unescaped (trusted, like cmark);
everything markdown generates is escaped, so text, code, alt and hrefs can
never break out of the markup they land in.

## testing

```sh
cargo test --release          # unit + safety + spec + real-post difftests
```

- tests/spec.rs runs every example from the official 0.31.2 spec (the
  corpus file is the test suite)
- tests/safety.rs pins the escaping guarantees
- tests/posts.rs diffs our output against pulldown-cmark on real blog
  posts (corpus/posts)

## speed

`cargo bench` (criterion, vs pulldown-cmark 0.13, default options):

| corpus        | fastmd | pulldown-cmark | speedup |
|---------------|--------|----------------|---------|
| spec (205 KB) | ~520us | ~635us         | 1.2x    |
| readme (3 KB) | ~4.6us | ~8.4us         | 1.8x    |
| posts (44 KB) | ~29us  | ~69us          | 2.4x    |

the spec corpus is the adversarial worst case (entity dense, reference
dense, html block dense); real world documents run closer to 2x.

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

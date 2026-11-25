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

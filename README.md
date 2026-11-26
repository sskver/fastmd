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

three scans are bounded the same way, because "nothing moves" is only one
of the ways a shape goes quadratic: a link destination stops after 32
unmatched `(` (the bound cmark uses, and the spec permits: "implementations
may impose limits on parentheses nesting"), an autolink candidate dies at
the next `<` (neither autolink form may contain one), and a resolved link
deactivates earlier link openers from a watermark instead of from the
bottom of the stack. round 5's sweep found a quadratic instance of each.

containers recurse through reused scratch buffers. per document the
steady-state allocations are: the output String, the input copy when it
contains `\r`, NUL or the marker bytes (see limits), the reference map
when the document has link definitions, one small child-range list per
`process_emphasis` level, the resume stack of the payload walk over a
link's children (reused across every image in the document), and growth of
the reused buffers; link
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
  unmatched `~~` stays literal. the reference binary has no strikethrough
  at all (cmark 0.31.2's source contains no trace of it; cmark-gfm is the
  one with the extension), so every `~~` case in the fuzz sets and the
  differential tables counts as a difference by construction, and
  strikethrough is checked against the spec text and pulldown instead.

### limits

deliberate bounds that turn adversarial inputs into degraded output
instead of a crash:

- recursion depth 1000 (`MAX_DEPTH`) for **block** containers: past it,
  blockquote and list markers become paragraph text (a 1001-deep `>` chain
  is where we and cmark part company). cmark itself nests arbitrarily (its
  C frames are tiny); ours are hundreds of bytes, so the cap is what keeps
  an adversarial document off the stack.
- **no inline input needs stack at all.** the walk that returns a link's
  payload boxes to the pool used to take one call frame per nesting level of
  a link/image chain, which aborted the process at 50000 levels on a 2 MB
  thread and 150000 on the 8 MB main one - and a stack overflow is not a
  panic, so `catch_unwind` cannot recover it and one payload took down the
  whole process. it is an iterative walk with an explicit resume stack now,
  and every recursion left in the crate is bounded by `MAX_DEPTH`. measured:
  a 400000-level image chain converts on a **64 KB** stack, and the worst
  combination the caps allow (1000 blockquote levels with a 1000-level inline
  chain inside) needs about 1.3 MB of release-build stack. no thread-size
  requirement, no input-size requirement, no timeout requirement.
- inline nesting matches cmark byte for byte at 20000, 40000 and 100000
  levels of image and link depth. the one place the inline cap bites:
  delimiters *inside* a chain deeper than 1000 stay literal, where cmark
  resolves them (`![`*1000 + `*a*` + `](u)`*1000 renders `alt="*a*"`, cmark
  renders `alt="a"`). pinned by `inline_depth_cap_keeps_deep_delimiters_literal`
- link labels are capped at 1000 bytes, the same limit cmark enforces
  (MAX_LINK_LABEL_LENGTH); a longer label never matches a definition.
- byte offsets inside the inline pass are `u32`, so a single inline span
  (paragraph text, list item content) must stay under 4 GiB. documents
  over 4 GiB are not supported.

the timing tests still run their conversions on 64 MB-stack threads, but
that is for the debug build, whose frames are several times larger than the
release ones - not because any input needs it.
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
  terminators (before the opener, after it, on a later line of the same
  paragraph, in a second span), definitions hidden in html blocks *and*
  definitions that are not hidden because the block closed on its own
  opening line (every block type that can close that way: comment, PI,
  CDATA, declaration, type-1), definitions inside list items, definitions
  on the continuation line under a list or quote marker (which are not
  definitions), definitions that *are* definitions because they are an
  item's whole content (R6-5, including the form whose destination is on
  the next line), definitions inside a comment or a fence inside a
  container, and the ones that escape such a block by being outdented past
  it, a definition two columns into an item and the same line four columns
  in (that one is indented code), an item ending in indented code taking no
  lazy line, an empty container line opening no content, lazy continuation
  lines four spaces past their container's content column, custom-element
  html blocks (a tag named like a block tag plus a suffix, and a
  self-closing pre element), cmark's type-1 start condition (no bare slash
  after the tag name), the backtick-fence info-string rule seen from the
  block-start test, tab stops in the run after a list marker, the inline
  depth cap, deep inline nesting on a 64 KB stack, forward references at
  any list depth, emphasis pairs
  that must not cross an already-matched pair, emphasis that must not pair
  across an image or link child boundary (including the mixed `*_` run
  that closed an `<em>` it never opened), a deterministic 20k-case byte
  fuzz, a 4k-case raw-HTML token fuzz (the construct-sized shapes single
  characters never assemble), the pathological inputs below with a
  termination bound, and `shapes_scale_linearly`: each shape generated at
  n and at 2n, both timed best-of-N on a big-stack thread, growth checked
  against a per-shape cap and the 2n time against a per-shape absolute
  bound
- what the guard scales its bounds by, and what decides whether to run at
  all, changed in round 6 (R6-3). it used to time a prose control and use
  that one number for both jobs, and both jobs were wrong: prose is the
  thing under test, so a constant factor on the most common path in the
  world scaled every bound out of sight, and past 2.2x it turned into a
  skip instead of a failure. and one ~470us sample cannot see the
  scheduler, because contention inflates a run in proportion to how long
  it is exposed - a 1ms sample still finds a gap while the 2ms sample next
  to it does not, which reads as 3.5x growth on a linear shape. the guard
  now times a *machine reference* that runs no fastmd code at all: copies
  of a 4 MB buffer with a checksum over each, timed at six run lengths from
  0.5ms to 16ms. the longest rung says how fast the box is, and every
  rung-to-rung ratio must stay near 2.0 because each rung is exactly twice
  the work of the one before, so a ratio over 2.6 means the table is
  measuring the scheduler and the run is skipped. prose is a row in the
  table instead, under the linear cap, so a slowdown on the fast path
  fails. measured with four busy loops pinned to the four cores the test
  runs on: the round-5 design failed 2 of 8 runs while its control reported
  a clean spread of 1.01-1.16; over 14 runs the ladder design failed once,
  passed 3 and skipped 10, and the skipped runs are the ladder doing its
  job - the rung growth read 3.1-3.6x where the old spread read 1.0. under
  double load (eight loops on the same four cores) all 8 runs skipped and
  none failed. it still fails rather than
  skips when a fix is walked back: with round 5's captured-range post-pass
  restored the guard names five rows while the reference reads scale 0.98,
  spread 1.01. a row that trips is timed a second time before it counts; a
  row too small to time is mis-sized rather than load-affected, so it
  counts at once instead of going through the retry. the median growth of
  the linear rows is printed as the reader's own tell
- against the reference `cmark 0.31.2 --unsafe`: every corpus file is
  byte-identical (that includes this README and REVIEW.md), the spec
  suite is 652/652, and a differential fuzz over 40,000 generated documents
  (random characters, emphasis soup, raw-HTML tokens, block-structured
  soup, nested image/link chains, bracket and paren soup; `examples/fuzzcm`
  and `examples/fuzzgen`) agrees on 92-100% of inputs per generator, with
  no panics and no timeouts. the emphasis-soup generator scores 80-82%
  only because the reference has no strikethrough at all, so every `~~`
  document counts as a difference by construction. against the build round
  6 reviewed it fixes 117 of those inputs and breaks none; the older
  claims (43 fixed at 6000 inputs, 93 at 12000 on the block-structured
  generator) still hold. what is left is adversarial rather than common:
  one tab shared by two container levels (a bullet, a tab, a nested bullet,
  and a line under it indented by two tabs: cmark spends that one tab on
  both levels and drops the indent, we keep two spaces), block nesting past
  the depth cap, a handful of cmark quirks (a comment start inside a
  comment, and a definition destination of `>` where cmark writes `%3E`),
  and the blank-line and container-prefix combinations the block-soup
  generator assembles

## speed

`cargo bench` (criterion, vs pulldown-cmark 0.13, default options;
`taskset -c 2-5` on a Ryzen 7 7800X3D; expect a few percent of machine
drift between sessions):

| corpus        | fastmd | pulldown-cmark | speedup |
|---------------|--------|----------------|---------|
| spec (205 KB) | ~546us | ~607us         | 1.11x   |
| readme (3 KB) | ~4.9us | ~8.3us         | 1.69x   |
| posts (44 KB) | ~34us  | ~62us          | 1.80x   |

the spec corpus is the adversarial worst case (entity dense, reference
dense, html block dense); real world documents run closer to 2x. the
rounds 3 and 4 work was not free on these - measured against `7455c87`
in one session with `cargo run --release --example ab`, three runs each,
it was +1.1% on spec, +2.6% on posts and +4.2% on readme, and an earlier
version of this file called that "within 1%", which held only for spec.
round 5's fixes took most of it back: the same paired measurement now
puts this build *ahead* on spec (547us against 560us, -2.3%) and 1.2%
and 2.5% behind on posts and readme, because the per-link delimiter
marking is gone and the link-tail and autolink scans are bounded. round
6's fixes cost more than they save on these three: measured against
`8355c96` in one session, three runs each, +3.3% on spec, +1.7% on posts
and +1.3% on readme. the inline half is not what costs: with the inline
changes taken back out of this build the corpora measure the same within
noise (spec 570us against 571us paired), so the inline work is neutral on
normal documents and a 100-2000x win on the shapes it targeted. the cost
is the reference scan and the block stage, which grew the checks that make
definitions in and around containers come out like cmark's - and the spec
corpus is definition-dense, so it pays the most of the three.

pathological shapes are where the no-splice design pays off. every column
is the same machine and the same harness, `cargo run --release --example
patho` (converted in process, best of 3, pulldown-cmark 0.13 timed the
same way in the same run). `02642c2` is the build round 1 reviewed,
`e9e8d13` round 2, `7455c87` round 3, `e9e8e2c` the build round 4
reviewed, and `now` is HEAD:

| input                   | 02642c2 | e9e8d13 | 7455c87 | e9e8e2c | now   | pulldown   |
|-------------------------|---------|---------|---------|---------|-------|------------|
| `"- " * 4000 + "a"`     | 6.80s   | 12ms    | 13ms    | 13ms    | 11.6ms| 0.2ms      |
| `"*a* " * 50000`        | 5.79s   | 4.8ms   | 4.9ms   | 4.7ms   | 4.5ms | 8.6ms      |
| `"*a" * 50000`          | 1.44s   | 1.7ms   | 1.7ms   | 1.6ms   | 1.6ms | 2.4ms      |
| `"[" + "][[" * 50k`     | 2.35s   | 32ms    | 32ms    | 31ms    | 31ms  | 4.7ms      |
| `"[](" * 50000`         | 3.47s   | 1.4ms   | 1.6ms   | 1.4ms   | 1.4ms | 6.2ms      |
| `"<http://" * 50000`    | 4.38s   | 0.8ms   | 0.9ms   | 0.9ms   | 0.9ms | 3.1ms      |
| `"a <!-- " * 50000`     | 16.2s   | 14.4s   | 1.3ms   | 1.4ms   | 1.5ms | 3.0ms      |
| `"a <?" * 50000`        | 9.4s    | 9.4s    | 0.6ms   | 0.9ms   | 1.0ms | 2.6ms      |
| `"a <![CDATA[" * 12500` | 1.61s   | 1.45s   | 1.79s   | 0.8ms   | 0.9ms | 1.4ms      |
| `"a <!X " * 50000`      | 14.1s   | 12.3s   | 400ms   | 1.0ms   | 1.0ms | 2.6ms      |
| badge flood n=8000      | 131ms   | 472ms   | 594ms   | 532ms   | 1.0ms | 1.6ms      |
| 800-level indented list | 445ms   | 359ms   | 357ms   | 405ms   | 371ms | 2.5ms      |
| 800x800 marker list     | 1.20s   | 1.03s   | 1.01s   | 1.25s   | 1.02s | 1.3ms      |
| `")\````" * 26664`      | 1.20s   | 1.18s   | 1.28s   | 1.29s   | 1.27s | 1.7ms      |
| `"**"*n+"a"+"`**"*n`    | 75ms    | 70ms    | 136ms   | 87ms    | 0.5ms | 1.7ms      |
| 20k nested `>`          | overflow| 48ms    | 51ms    | 55ms    | 50ms  | nests fine |
| `"***\\" * 40000`       | 1.26s   | 2.90s   | <10ms   | 1.33s   | 1.8ms | 2.9ms      |
| `"***]***" * 40000`     | 2.04s   | 3.16s   | 10ms    | 1.32s   | 2.7ms | 11.5ms     |
| `"__<?"*n+"a"+"]]>"*n`  | <10ms   | <10ms   | 280ms   | 280ms   | 3.6ms | 6.4ms      |

how to read it: the `now` and pulldown columns are one `patho` run, so
they are comparable with each other on every row. the four build columns
before them were measured in earlier sessions, one run per build, and are
not comparable with `now` across that gap - they carry process start-up
that the in-process columns do not, and the machine moves a few percent
between sessions anyway. on the three round-4 rows the four
historical builds are CLI measurements (`<10ms` is their resolution)
while `now` and pulldown are the in-process ones; the 20k-nested row is
CLI throughout. where a row seems to move a lot, the two builds were
re-timed
together before believing it: the badge flood's 532ms -> 666ms was mostly
session drift, 580ms vs 620ms in one run - and round 6 took the whole row
down to 1.0ms, so that argument is history now.

what the columns say, plainly:

- the four raw-HTML floods are linear now. comment and PI were fixed in
  round 3; `<![CDATA[` and the `<!X` declaration were still quadratic at
  `7455c87` (1.79s and 400ms) and are 0.9ms and 1.0ms now.
  `shapes_scale_linearly` measures 1.9-2.0x growth for a 2x input on all
  four. round 4 also found the declaration was *wrong*, not just slow:
  its `>` was rejected when it sat on a later line of the same paragraph,
  which the spec and cmark both accept.
- the three round-4 rows are shapes round 4 found by sweeping 800
  patterns. `***\` and `***]***` are emphasis runs broken by an escape or
  a bracket: round 3's fix for misnested emphasis (a run keeps the hop
  target of the pair it closed) made them quadratic again, 1.33s and
  1.32s at `e9e8e2c` after under 10ms at `7455c87`. the backward search
  followed a matched pair's hop to the pair before it, and that pair's hop
  to the one before that, so every closer walked the whole chain of earlier
  pairs; the hop now re-checks the class floor, which is the same bound the
  step-by-step walk already honours, and they are 1.8ms and 2.7ms. the
  autolink row is `"__<?"*n + "a" + "]]>"*n`: an unclosed `<` is an
  autolink candidate, and each one checked the *content* of everything up
  to the next `>` before rejecting it, two full passes over the rest of the
  span per `<`. it was under 10ms at `02642c2` and `e9e8d13` and 0.28s from
  `7455c87` on. a candidate now dies at the next `<` (neither autolink form
  may contain one), and consecutive `<` scans cover disjoint bytes, so it
  is 3.6ms and measures 2.01x growth.
- round 5's sweep of 800 repeated patterns turned up a family the earlier
  rounds had missed: inline-link tails that never balance. every `[x](`
  starts a destination parse, the destination's parens never return to
  depth zero, and the parse ran to the end of the span per candidate.
  cmark stops after 32 unmatched `(` (pulldown caps too, and the spec
  allows both: "implementations may impose limits on parentheses
  nesting"); we now use the same bound. two more walks had the same
  shape: a resolved link re-marked every delimiter after its opener, and
  re-deactivated every earlier bracket opener, once per link. all of
  these are in the table below, at the same ~320 KB size, one `patho`
  run. the nine shapes that moved are the whole of that family:

| input                                   | e9e8e2c | now   | pulldown |
|-----------------------------------------|---------|-------|----------|
| `"(](u)[x]" * 40000`                    | 1.05s   | 9.3ms | 11.9ms   |
| `"(](u)-->[x]" * 29090`                 | 3.02s   | 8.7ms | 10.1ms   |
| `"[]()[" * 50000`                       | 840ms   | 2.4ms | 5.7ms    |
| `"![ \n"*n + "a" + "](u)"*n`            | 480ms   | 3.8ms | 5.0ms    |
| `"[x]: /u\n[" * 40000`                  | 915ms   | 4.3ms | 9.8ms    |
| `"[x]: /u\n__![" * 32000`               | 365ms   | 4.2ms | 9.1ms    |
| `"([x]"*n + "a" + "<!-- c -->\n](u)<"*n`| 365ms   | 3.3ms | 5.8ms    |
| `"<http://](u)[[" * 22857`              | 265ms   | 2.2ms | 3.7ms    |
| `"[x]: /u\n(["*n + "a" + "-->[x]"*n`    | 765ms   | 4.0ms | 8.1ms    |

  the image row changed the *output* as well as the time: its alt stopped
  at the depth cap (1 KB of a 40 KB attribute), and it now matches cmark
  byte for byte, at 20000, 40000 and 100000 levels of nesting.
- three shapes from that sweep were still quadratic, and round 6 found the
  reason they, the badge flood and the nested-emphasis chain all shared:
  `process_emphasis` walked the inside of every pair its own level had
  matched, a pass the flat algorithm never needs. for a chain of n nested
  pairs that is O(n) per level, so the chain is quadratic - 3.7s at 300 KB
  and 58s at 1.2 MB for `"*a "*n + "b" + " a*"*n`, which is the shape the
  README never listed at all. the walk settles every closer in the range as
  it goes, and a closer that has matched keeps its hop target, so the
  interior is already settled when the pair is recorded: the post-pass
  changed no output in 216000 fuzz documents. with it gone, five of the six
  shapes that had been quadratic in the inline pass are linear; the sixth
  is quadratic for a different reason (below). the `now` and pulldown
  columns are one
  `patho` run on this box; the `8355c96` column is the same shapes through
  the CLI harness, which adds process start-up and is why the two
  1.0ms-scale rows below are quoted from the review's in-process run
  instead:

| input                                        | 8355c96 | now   | pulldown |
|----------------------------------------------|---------|-------|----------|
| `"*a "*n + "b" + " a*"*n` (300 KB)           | 3.67s   | 2.4ms | 4.8ms    |
| `"_"*n + "a" + "*\(_"*n` (160 KB)            | 2.76s   | 1.8ms | 3.4ms    |
| `"**"*n + "a" + "!`***"*n` (250 KB)          | 671ms   | 1.1ms | 3.3ms    |
| `"***"*n + "a" + "]<a@b.c*"*n` (320 KB)      | 872ms   | 1.8ms | 5.0ms    |
| badge flood n=8000                           | 552ms   | 1.0ms | 1.6ms    |
| badge flood n=26000 (260 KB)                 | 5.33s   | 9ms   | -        |
| `"!["*150000 + "a" + "](u)"*150000` (900 KB) | abort   | 8.5ms | 18.9ms   |
| `"__1. <http://"*n + "a" + "__"*n` (315 KB)  | 744ms   | 460ms | 3.1ms    |

  the last row is the one shape from that list that is still superlinear:
  3.97x growth for a 2x input. its emphasis pairs are linear now like
  every other emphasis shape's, and what is left is the block stage - the
  `1. ` markers nest an ordered list, and each level re-copies the rest of
  its buffer through the scratch, the same cost the deep-list rows have
  (3.7-4.1x there too on the `ordered chain` row of the scaling table).
  the nested-image row is also the one that used to *abort*: 150000 levels
  overflowed the main thread's 8 MB stack, and 50000 levels overflowed a
  2 MB one, on every build from round 2 to this one.
- two more are linear but carry a slow constant, 30-45x pulldown at the
  same size: `"- "*n + "a" + "\n"*n` (295ms) and `">"*n + "a" + "<`"*n`
  (312ms).
- the badge flood (`"*[_a" * n + "_](u)*" * n`) was quadratic from round 2
  on and stayed that way through three rounds of measuring it honestly
  without fixing it: the round-2 arena work made it *slower* (131ms ->
  472ms), round 3's "3.4s -> 0.5s" compared n=20000 against n=8000, round
  4's fix for emphasis pairing across an image boundary cost it ~7%, and
  round 5's removal of the per-link delimiter marking paid that back (552ms
  against 577ms, paired best-of-5). none of that touched the exponent,
  because the cause was never the link pass: the shape is a chain of nested
  images each holding an emphasis pair, and the captured-range post-pass
  re-walked every pair's interior at every level. it is linear now, 1.0ms
  at n=8000 and 9ms at n=26000 against 5.3s, and its guard row moved from a
  5.5x growth cap to the linear 3.0x at twenty times the size.
- deep nested lists are unchanged across all four rounds: the 800-level
  indented list has been 0.36-0.45s the whole way, and round 2's
  "1.7s -> 0.38s" measured the 800x800 marker list, which is ~1.1s.
- the `")\````"`, `"**"*n+"a"+"`**"*n` and 20k-nested-`>` rows are shapes
  round 3 found by sweeping 600 patterns; the first two were quadratic at
  `02642c2` as well.

known remaining superlinear shapes, honestly: the escaped-backtick flood
(quadratic in n, and the only converter of the three that is: an escaped
backtick leaves a run of 2 behind and every later run is 3 long, so each
code-span search walks to the end of the span looking for a closer of
length 2 that never comes, while cmark gives up on a run once and moves
past it, and pulldown takes 1.6ms for the same 160 KB),
`"__1. <http://"*n + "a" + "__"*n` (3.97x growth, block stage), and deep
nested lists (cost grows with size x container depth, worst when the input
is a repetition of one deep prefix line). two more are linear but carry a
slow constant, 30-45x pulldown at the same size (above). of the shapes
round 5 left quadratic, round 6 fixed the star-backtick tail and the
autolink-star flood and kept the ordered-list one; of the shapes round 4
named, round 5 fixed three and round 6 fixed the badge flood. the
odd-length `**`/backtick flood, quadratic once past the depth cap since
round 3, is linear now too (0.5ms at n=20001 against 86ms, 2.08x growth).

nothing here aborts the process. that claim was *false* at `8355c96` - a
deep image chain overflowed the stack, and a stack overflow is not a
panic, so nothing upstream could catch it - and it is true now, pinned by
a test that converts a 400000-level chain on a 64 KB stack. every shape
above is pinned by `shapes_scale_linearly`, which caps each shape's growth
for a 2x input *and* puts an absolute time on it, scaled by the machine
reference rather than by any fastmd path. the bound is a ratchet against
today's build, not a memory: it catches a constant factor that appears
from here, and round 2's badge slowdown (3.2x at the guard's size) is
already in the baseline, so a bound that would have caught it would fail
today's build too. the `**`/backtick shape stays pinned by
`pathological_inputs_terminate` as well, since its cost used to switch on
at a threshold rather than scale smoothly.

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

# fastmd in detail

the short version is in the [README](../README.md). this is the long one.

## design

three stages:

- a block parser that follows cmark's algorithm line by line (`src/doc/`).
  every line is matched against the stack of open containers (quote prefix,
  item indent), may open new blocks, and then its text is added to the
  innermost leaf. the result is a flat arena of nodes (`Vec<Node>`, linked by
  index) plus a `Vec<Line>` of byte ranges into the source: a leaf block keeps
  ranges, not copies, so nesting depth costs nothing per level. link
  reference definitions are consumed when their paragraph closes, so every
  definition in the document is known before the first inline is rendered
- a walk over the tree (`src/render.rs`) that writes the block markup into one
  output String, following cmark's html renderer. the walk is iterative (a
  node has parent, first child and next links), so container depth needs no
  stack (a footnote definition renders into a buffer of its own through one
  recursive call, bounded by `MAX_DEPTH`)
- an inline pass per text span: simd scans (AVX2 or SSE2) jump between interesting bytes,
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

per document the steady-state allocations are the output String, the input
copy when it contains `\r` or NUL, the reference map when the document has
link definitions, and growth of the reused buffers (the node and line arrays
are kept in a thread local pool between documents); link
payloads (dest/title) come from a pool that recycles its boxes, and text
runs, delimiter runs and emphasis matches allocate nothing.

a few lines at the top level skip the container walk: an empty line, a line
of plain prose that cannot start anything, a line inside an unindented
top-level fence, and a one line ATX heading. they are the same result as the
general path, only without looking at containers that are not there.

the gfm extensions are hooks into the same algorithm, the way cmark-gfm has
them (`src/doc/gfm.rs`): one hook can open a block from a line the core did
not claim (a table header under a paragraph, a table row, a task box, a
footnote definition), and one says whether an open extension block continues
on a line. a new block syntax is one more arm there.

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
  line endings normalize to LF. a byte order mark at the start is skipped.
- `~~strikethrough~~` (a GFM extension, not CommonMark) is always on.
  unmatched `~~` stays literal. cmark 0.31.2 has no strikethrough, so every
  `~~` case in the differential fuzz counts as a difference by
  construction.
- what counts as punctuation or whitespace next to `*` and `_` is cmark's answer
  for every Unicode code point (`src/inline/punct_table.rs`, checked by
  `review/flanking.sh`).
- the other GFM extensions are options, see below.

## GFM extensions

`--gfm` (or `Options::tables`, `Options::tasklists`, `Options::footnotes`,
`Options::autolinks` and `Options::single_tilde` one by one) turns on the
extensions below, rendered like cmark-gfm 0.29:

- pipe tables: `<th align="...">`, short rows padded, long rows cut, `\|` for a
  pipe in a cell, a table ends at a blank line or the next block
- task lists: `- [ ]` and `- [x]` items get a disabled checkbox. cmark-gfm's
  quirks are followed on purpose: a box is "checked" if the item's first line
  contains `[x]` anywhere, nothing after the box makes the item behave like an
  empty one, and an item that opens on the same line as another marker, or sits
  in a blockquote, gets no box
- footnotes: `[^label]` references and `[^label]: body` definitions collected
  into a `<section class="footnotes" data-footnotes>` at the end of the
  document, numbered by first reference, with `fnref-label-K` ids and `↩`
  backrefs spliced into each note's last paragraph. the cmark-gfm quirks are
  reproduced on purpose: labels may not contain whitespace (the published GFM
  spec says otherwise) but may contain `[`, matching is case-insensitive while
  ids keep the definition's case, a reference immediately followed by a
  *parsable* `(` link tail is a link instead, an unreferenced note is dropped
  but its body is still parsed (references inside it get numbers, and a note
  they point at renders in the section even when nothing else uses it), a
  shadowed duplicate definition's body is parsed for the same side effects,
  definitions can interrupt paragraphs, tables and even lazy blockquote
  lines, and note bodies continue on 4-space-indented or lazy paragraph lines
  with fence state deciding what "lazy" means
  (a `!` right before `[^` is plain text, so `![^1]` is a reference after a bang)
- autolinks: `www.example.com`, `http://`, `https://` and `ftp://` urls and email
  addresses become links without angle brackets. matching follows cmark-gfm's
  autolink extension closely: urls are taken from the raw source where the
  scanner meets them (never inside a link label), so an entity stays as written
  and a backslash stays in the url; trailing punctuation, an unbalanced `)` and
  a trailing `&name;` are left out; a `www.` link needs a dot and no underscore
  in the last two domain segments; emails are found afterwards in the merged
  text of a paragraph, so `_a@b.cc_` is emphasis around a link, and an email
  whose at sign is an entity (`a&#64;b.cc`) is found too. host names may hold
  symbols and emoji: only real punctuation ends one, with cmark-gfm's own table
  of which characters that is
- one tilde strikethrough: `~text~` is `<del>` as well as `~~text~~`. a run of
  one or two tildes can open or close, a longer run is plain text, only runs of
  the same length pair (otherwise cmark-gfm gives up on the pair and drops every
  delimiter between), and `*` and `_` look past the tildes around them when they
  work out whether they can open or close, so `*a~*b` is emphasis. without this
  option only `~~text~~` is strikethrough, as before

`review/fuzzgfm.sh` compares them with cmark-gfm on generated inputs, 4000 per
set. `GFM_EXT=table,tasklist,footnotes,autolink,strikethrough` turns everything
on, on both sides:

| sets | agreement |
|---|---|
| tables and task lists (4) | 100% on the two structured ones, 99.97% on the others |
| autolinks (5) | 100% |
| one tilde strikethrough (2) | 99.95% and 99.97% |
| footnotes (2) | 99.80% and 99.72% |

the footnote sets are deliberately adversarial (empty labels, labels with
backslashes, brackets or newlines, definitions adjacent to table delimiter
rows). inputs where plain fastmd already differs from plain cmark-gfm, because
that follows the older 0.29 spec, are skipped. the known differences are a table
header that is itself a lazy continuation line, a
definition line used as a table header (`[a]:` on the line above `|-|`:
cmark-gfm's table scanner claims it before the definition scan reads its
next-line destination), a reference whose label spans a newline, note bodies
continued at the definition's own content column, and a few exotic
blank-checkbox combinations. strikethrough was always on.

## hooks

`--features hooks`, off by default. `to_html_with(src, &opt, &mut hooks)` renders like `to_html_opt` and calls your `Hooks` implementation at the points below. every method has a default that does nothing, so you implement the ones you need.

most hooks *decorate*: you get a small struct, edit it, and the writer renders its normal tag with your edits, so adding an id does not mean re-writing headings. three hooks *replace* (code blocks and raw html), and they can decline.

| hook | you get | you can |
|---|---|---|
| `heading` | `level()`, `html()` (the rendered content), `text()` (plain text, references decoded, markup removed) | `set_id`, `add_class`, `attr`, `before`, `after` (both inside the tag), `set_inner_html` |
| `link` | `dest()`, `title()`, `text()`, `is_autolink()` | `set_dest`, `set_title`, `remove_title`, `attr`, `unwrap` (keep the label, drop the `<a>`) |
| `image` | `src()`, `alt()` (plain text), `title()` | `set_src`, `set_alt`, `set_title`, `remove_title`, `attr`, `wrap` (html around the `<img>`), `replace` (your own html instead of the `<img>`) |
| `table` | | `before`, `after` |
| `code_block` | `info()`, `lang()`, `code()`, `is_fenced()`, `default_html()` | write to `Out` and return `Handled::Yes`, or `Handled::No` for the default |
| `html_block`, `html_inline` | the raw html | the same |

what to know:

- text a hook may want (`text()`, `alt()`, `code()`, `default_html()`, and the decoded `dest()`, `src()`, `title()`, `info()`) is worked out the first time you ask and not before, so a hook that does not look at it does not pay for it. the readers take `&self` and hand back a `&str` that lives as long as the context, so you can hold several at once and read them while you call a setter, without copying (`let dest = l.dest(); if dest.starts_with("/") { l.set_dest(format!("/blog{dest}")) }`). a value read after a setter is the edited one.
- `Out::push_html` writes raw html, `Out::push_text` escapes. attribute values are escaped for you, and an attribute name with anything outside letters, digits and `-_:.` is dropped, so a name cannot close the tag.
- a heading hook runs after the heading's content is rendered, so a link inside a heading has met its own hook by then. a replace hook that returns `Handled::No` has whatever it wrote thrown away.
- `Options::safe` comes first. raw html is replaced before an html hook could see it (those two hooks are not called in safe mode), and the `javascript:` check runs on the destination that is finally written, after your rewrite, so a hook cannot get past it. a code block hook still runs in safe mode.
- `Hooks::wants()` says which points an implementation uses. the default is all of them, which is always correct. an implementation that knows it only uses a few can return them (`Wants::HEADING | Wants::LINK`) and the writer skips the preparation for the rest. forgetting a point there means that hook is never called.
- state lives in your struct: collect a table of contents in `heading`, read it after `to_html_with` returns.

what it costs, measured on the corpora (nothing else running): a build with the feature compiled in, and plain `to_html`, is the same speed as without it. a hook set that asks for every point and changes nothing costs about 2 to 5 percent, and one that declares what it uses costs nothing for the rest. the job from the readme (an id on every heading, a prefix on relative links, streamed) takes 51 / 5.4 / 425 us on posts / readme / spec, against 89 / 9.3 / 623 us for the same job over pulldown-cmark's events.

`tests/hooks.rs` holds the checks: a hook set that changes nothing (asking for every point, reading everything, declining every replace) reproduces `to_html_opt` byte for byte on the corpora in four option sets and on 15000 generated documents, and each job in `examples/hooks_blog.rs` has a test.

not covered: custom block or inline syntax, source positions, the footnote section, per-cell table hooks, and inline code spans.

## events

`--features events`, off by default. `events::Parser::new(src)` (or `new_ext(src, opt)`) is an iterator of `Event`s in the shape of pulldown-cmark's, and `events::push_html` writes a stream back as html. it is a second consumer of the same parser, so `to_html` is untouched.

- text events carry decoded text (references resolved, backslash escapes gone) as a `CowStr`: borrowed from the source where it can be, stored inline when it is 22 bytes or less (no allocation), boxed otherwise.
- a tight list has no `Paragraph` events around its items' text, as in pulldown-cmark. a code block's lines are `Text` events with their newlines, a raw html block is `Html` events per line between `Start(HtmlBlock)` and `End(HtmlBlock)`.
- `push_html` is held to the converter in the tests: the html it writes from a stream equals `to_html_opt` on every spec example, the corpora and 20000 generated documents, with tables and task lists on.

speed against pulldown-cmark's iterator (criterion, in process, us): posts 31.9 vs 43.5, readme 5.8 vs 6.4, spec 477 vs 416. writing the html back with `push_html` is 44 vs 55 on posts, 7.9 vs 7.1 on readme and 712 vs 557 on spec. so about the same speed, a bit faster on prose and slower on entity and html heavy text. if what you need is html, `to_html` and the hooks are the fast way.

not covered yet: the footnote section (a reference is a `FootnoteReference` and a definition arrives in place, the numbering is up to the consumer), extended autolinks, and source positions.

## limits

deliberate bounds that turn adversarial inputs into degraded output
instead of a crash:

- recursion depth 1000 (`MAX_DEPTH`) for **block** containers: past it,
  blockquote and list markers become paragraph text (a 1001-deep `>` chain
  is where we and cmark part company).
- **no inline input needs stack.** the walk over a link's payloads is
  iterative with an explicit resume stack, the event walk keeps its open
  links and images on one too, and every recursion left in the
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
- the destinations and titles that references copy into the output are capped at
  100000 bytes per document, or the length of the input if that is more, as in
  cmark. past it a reference stays text. without the cap one long definition
  used over and over made 512 MB of html from a 109 KB file.
- a code span opens with at most 1000 backticks, as in cmark 0.31.
- the maps of link definitions and footnotes use std's randomly keyed hash, so a
  file cannot be written whose labels all collide.
- the block parser keeps its offsets as `u32`, so the input must be under 4 GiB
  (after CRLF and NUL normalization, which can make it larger): `to_html_opt`
  panics beyond that, it does not wrap.
- byte offsets inside the inline pass are `u32`, so a single inline span
  (paragraph text, list item content) must stay under 4 GiB.

## correctness

- `tests/spec.rs` runs every example of the official 0.31.2 spec (652/652).
- `tests/safety.rs` pins the escaping guarantees and the url policy;
  `tests/posts.rs` diffs the output against pulldown-cmark on real blog
  posts; `src/tests.rs` holds the unit regressions, a 20k-case byte fuzz, a
  raw-HTML token fuzz and the `shapes_scale_linearly` timing guard;
  `src/tests_gfm.rs` holds the extension and safe-mode cases, whose expected
  output was generated by cmark-gfm and cmark.
- against `cmark 0.31.2 --unsafe`: every corpus file is byte-identical. a
  differential fuzz over generated documents (`review/fuzz.sh`) agrees on
  99.4-99.9% of inputs on the standard generators, 99.2% on forward
  references and 95.1% on raw HTML, with no panics and no timeouts. about 30
  of the 36 distinct raw-HTML disagreements are cmark quirks that contradict
  the spec text (`<!----->`, `<!--<!x>`, `<???>`). with `FUZZ_SAFE=1` the same
  generators are compared with cmark's default safe output.
- against cmark-gfm 0.29: `review/fuzzgfm.sh`, with the numbers and the known
  differences in the GFM extensions section above.
- `review/flanking.sh` compares what every Unicode code point is to the emphasis
  rules: 0 of 1.1 million differ from cmark.
- the test kit in `review/` is what the numbers above come from: 300
  golden cases (every minimized reproducer found so far, none still known
  open), the differential fuzzes, the pathological shapes, and a guard that
  proves a comment-only edit changed no code. see `review/README.md`.

## speed

`cargo bench` compares fastmd with pulldown-cmark 0.13 (criterion, default
options, on a Ryzen 7 7800X3D through `scripts/bench.sh`, which keeps everything
else off the cores it uses; expect more drift on a busy machine).
rebuilding the bench binary moves code around, and that alone shifts the
small cases by up to ~10% (pulldown-cmark's own numbers do it between builds
of unchanged code), so compare two versions in both orders before trusting a
few percent:

| corpus        | fastmd | pulldown-cmark | speedup |
|---------------|--------|----------------|---------|
| spec (205 KB) | ~230us | ~568us         | 2.5x    |
| readme (3 KB) | ~3.2us | ~7.5us         | 2.4x    |
| posts (44 KB) | ~18us  | ~57us          | 3.2x    |
| nasty (58 KB) | ~5.1ms | ~1.5ms         | 0.3x    |

nasty is `(\](u)\](u)\](u)[a]` repeated, the slowest pattern for fastmd that a
random search found. each `[a](` looks like an inline link, and its destination
is read until the limit of 32 open parentheses says it is none, then the next one
starts over. that limit keeps it linear.

the spec corpus is the worst case of the real ones: entity dense, reference dense, html
block dense. ordinary prose runs above 3x. the command line numbers
in the table at the top come from `scripts/cbench.sh`: the corpus repeated
60 times through each tool's CLI (process start and I/O included, best of
5, tools from nixpkgs, cmark in `--unsafe` mode to match fastmd's default).

where the time goes (`perf`, in-process): inline scanning, html escaping,
block dispatch and output copies each take 10-25%, with no single hot
spot. the work that paid off was the byte scans, not wider vectors: the
SSE2 tail load, an OR tree over the needle compares with two blocks per
iteration, fewer whole-document passes in `to_html`, run-based url encoding
and inline copies for short text runs. the same goes for call counts: a code
block whose lines follow each other in the source is escaped in one call
over the whole run instead of one per line (code lines in the spec average 16
bytes, so the per-call cost was most of it), which took ~12% off the spec.
`simd_find` and `simd_find_not` give a whole slice of 4 to 15 bytes one SSE2
compare: two overlapping 8 or 4 byte loads side by side, so only slices under
4 bytes still go through a byte loop (a slice of 16 or more ends with the masked
16-byte tail load). `simd_find_stop` and the short-span fallback of
`find_text` still loop byte by byte under 16 bytes. smaller ones in the same
spirit: a line that starts with a backtick is turned away as a fence before
its run is counted, and html escaping has a separate loop for each mode
instead of a test per byte.

two later ones, worth ~6-8% of the spec's cycles together and ~1% or less on the
readme and the posts: the escape loop classifies each block of 32 bytes once and
walks the hits in its mask (`simd_mask32`), as the bytes to escape come in
clusters like `</p>` and a new search from each one mispredicts, and a fence's
info string with nothing to decode is read from the source. it used to be copied
byte by byte and then loaded 4 or 8 bytes at a time, which stalls until every one
of those stores has landed.

the corpora have LF line endings and hardly a table, so they hid two slow
paths: the CRLF rewrite went a byte at a time (2.3x slower on posts with CRLF
endings than now), and a table row was copied and scanned twice.

tried and dropped:

- the mask walk for code spans too: short and mostly without a hit, +1%
  instructions on the readme and the posts
- keeping the state of `advance` in locals: no change in cycles
- folding the `\r`/NUL check into the parser's newline scan (a three byte set
  instead of one): saves the separate pass on posts but costs more than it saves
  on short-line documents like the spec
- stepping the block parser over a tab-free prefix in one go: 5% fewer
  instructions on the spec, the same cycles

for another 10-20% on the spec and readme corpora, build with profile
guided optimization: `scripts/pgo.sh` (needs an `llvm-profdata` matching
`rustc --version --verbose`'s LLVM; `nix shell nixpkgs#llvmPackages_23.llvm`
for rustc 1.99).

### wider vectors: AVX2 and AVX-512

what shipped: on x86-64 the inline pass uses one AVX2 scan (`find_text`), chosen at run time, with SSE2 as the fallback. AVX-512 is not used. the history, because the first attempt at wider vectors did not pay off:

a drop-in wider `simd_find`, measured on the same machine (Zen 4, full AVX-512):

| simd_find variant              | spec   | posts  |
|--------------------------------|--------|--------|
| SSE2, hand written (then)      | 512us  | 27.5us |
| AVX2 (`-Ctarget-cpu=x86-64-v3`)| 533us  | 28.3us |
| AVX-512 (`-Ctarget-cpu=znver4`)| 519us  | 25.7us |
| AVX-512 runtime dispatch       | 566us  | 31.8us |

most slices are under 64 bytes (paragraph text, individual lines), so a
wide block loop rarely runs more than once while the per-call cost goes
up. `-Ctarget-cpu=native` is equal or slightly slower here. SSE2 is the
x86-64 baseline, so `simd_find` itself needs no runtime detection. that table is
a wider drop-in for one needle scan, and it did not help. what did pay off later was a different
shape: `find_text`, one AVX2 scan that looks up each byte's two nibbles with
`pshufb` and finds every stop of the inline pass (the syntax characters, `&`
`"` `>`, and a space before a newline) at once, so text that needs no work is
crossed in one pass. it is chosen at run time with `is_x86_feature_detected!`
and the SSE2 code remains as the fallback. `find_long` does the same for the
`\r` and NUL check on whole documents. together with a one-pass code span
writer, a clean-text flag that skips escaping, simd skip-ahead in link
destinations and unescaping, and rendering contiguous paragraph lines
straight from the source, it took the posts corpus from ~25us to ~19us, readme
from ~4.3us to ~3.5us and spec from ~393us to ~338us (timed on one pinned core,
as in the README, not with criterion). the opt-in autolink sweep
also uses AVX2 at run time and SSE2 otherwise.

wasm32 built with `-C target-feature=+simd128` runs the SSE2 scans too:
`inline/sse.rs` has the SSE2 names on top of wasm's 128 bit vectors, and
`find_text` has a 16 byte version there. wasm cannot test for simd at run
time, so without the flag it takes the scalar scans. in node, best of 14, with
the copy in and out of wasm (the simd build also went through `wasm-opt -O3`):

| wasm, all GFM options and safe on | scalar | simd128 |
|-----------------------------------|--------|---------|
| posts (44 KB)                     | 108us  | 51us    |
| readme (3 KB)                     | 9.7us  | 7.2us   |
| spec (205 KB)                     | 792us  | 547us   |

other targets have no simd path. their `simd_find` reads a `u64` at a time
and finds the first matching byte with the exact zero-byte trick, in safe
code. a byte-at-a-time loop there was the whole reason fastmd lost to
pulldown-cmark on a raspberry pi (11.5% of branches mispredicted, 60% more
instructions per run than pulldown-cmark); reading 8 bytes at a time cut the
posts corpus from 1.36ms to 0.71ms on a pi 3 b+. there is no neon path.

### pathological inputs

`cargo run --release --example patho` times each shape at n and 2n
(best of 3). all but two of the 41 shapes in that table grow linearly
(1.9-2.3x for 2x input):

| shape                   | growth for 2x input | note                          |
|-------------------------|---------------------|-------------------------------|
| indented list depth     | 4.0x                | cost grows with size x depth  |
| marker list width       | 3.5x                | 625 KB takes 0.1 ms           |

the two that are left are nesting: every line is matched against each open
container, so a line that sits d levels deep costs d steps, and nothing nests
deeper than 1000 levels. that bound is what keeps "a deep list, then many empty
lines" linear instead of quadratic in the line count (80000 nested items and 80000
newlines take about 0.3 seconds, the one shape that is still tens of times
slower than pulldown-cmark). no level copies its content: leaf blocks are ranges
into the source. a long run of closing emphasis delimiters over many openers
used to be quadratic too, and is linear now.

nothing aborts the process, and every shape above is pinned by
`shapes_scale_linearly`, which caps each shape's growth and puts an
absolute time on it, scaled by a machine reference that runs no fastmd
code. a size cap and a timeout are still sensible for untrusted input.

## unsafe code

the crate is not `forbid(unsafe)`; the sites are few and each is local:

- `from_utf8_unchecked` in `inline/` (the event walker too), `entities.rs` and `render.rs`: every
  slice is split at an ASCII boundary byte, and every block line is a range
  that starts and ends on a character boundary, so the UTF-8 invariant holds
  by construction. the block ranges are the part that can break (a partly
  consumed tab once made a line start inside a character), so debug builds
  assert both ends of every line in `line_text` (`render.rs`), and
  `review/utf8fuzz.sh` checks that the output is valid UTF-8 on tab-heavy and
  non-ASCII input
- SSE2 intrinsics in the byte-scan helpers of `inline/simd.rs` (`simd_find`,
  `simd_find_not` and `simd_find_stop`). all three have an exhaustive
  boundary test against the obvious byte loop, at every length, hit
  position and start offset around the 16-byte block edges, and for
  `simd_find_stop` at every byte value on the edges of its signed-compare
  trick (0x20/0x21, 0x7f/0x80, 0xa0). slices of 4 to 15 bytes are read by
  `load_short` with two overlapping unaligned loads that stay inside the
  slice; the test also plants several needles per short slice (so a hit can
  sit in either load) and checks that a NUL needle never matches the lanes
  the short load leaves zeroed.
- SSE2 intrinsics in `simd_mask32`, the same loads as a 32 bit mask, tested
  against the byte loop at every length up to 40 with two hits at every pair of
  positions. its non-x86 version is built for the tests too and checked there.
- AVX2 intrinsics in `inline/simd.rs` (`find_text` and `find_long`), both `target_feature` functions called only after `is_x86_feature_detected!`. `find_text` is tested against the obvious byte loop with every byte value, and at every length up to 70, hit position and start offset (both of its modes), with an escape or a space planted before the stop. `find_long` is tested against `simd_find` at every length up to 200 and hit position.
- wasm simd128 intrinsics in `inline/sse.rs` and `find_text_wasm`, compiled only
  when the build turns simd128 on. the scans on top are the SSE2 ones above. the
  whole thing was compared with the native build on 8.8 million random documents
  under random options
- SSE2 and AVX2 intrinsics in `autolink.rs` (`find_pat` and `find_all`, which
  look for `www.`, `://` and `@` a block at a time; the AVX2 version is a
  `target_feature` function called only after `is_x86_feature_detected!`).
  they are tested against the obvious loop around the block edges, with the
  patterns planted at every position that matters, and the AVX2 one also on
  random text at several densities.
- one raw small copy in `push_run` (overlapping loads and stores for runs
  up to 32 bytes), tested at every length.
- one in `push_rewritten` (16 bytes of text, then 8 of the entity, into 24
  reserved, with the length set to what was meant). escaping is tested against a
  byte at a time version with pairs of specials and character references placed
  across the block edges.

## development

```sh
nix develop                    # cargo, clippy, rustfmt, cmark 0.31.2, python3
cargo test --release           # unit + safety + spec + real-post difftests
cargo clippy --release --all-targets
cargo test --release --all-features             # the events and hooks features too
cargo clippy --release --all-targets --all-features
review/run_cases.sh            # golden cases against cmark
FUZZ_N=4000 review/fuzz.sh <base-commit>   # differential fuzz, lists inputs newly wrong
GFM_EXT=table,tasklist,footnotes,autolink,strikethrough review/fuzzgfm.sh  # extensions vs cmark-gfm
review/patho.sh                # slow and crashing shapes
review/flanking.sh             # every code point next to emphasis, against cmark
review/utf8fuzz.sh             # tab and non-ASCII fuzz, valid UTF-8 output (DEBUG=1 for the assertions)
cargo bench --bench convert    # vs pulldown-cmark
cargo bench --features events --bench events   # the event stream vs pulldown-cmark
cargo run --release --features events,hooks --example shapes_time   # one job through hooks, events and pulldown-cmark
scripts/bench.sh cargo bench --bench convert   # same, on quiet cores (see below)
scripts/bench.sh nix shell nixpkgs#md4c nixpkgs#cmark nixpkgs#comrak nixpkgs#python3 -c scripts/cbench.sh   # the cli table
```

`scripts/bench.sh <command>` pins the command to cores 2-5 (`BENCH_CPUS` to
change), moves all your other threads off those cores and their SMT
siblings while it runs, pauses baloo, and restores everything on exit. no
root needed. with a browser and a chat client open it reproduces the
numbers of a fully idle machine to within 1-3%.

a change is ready when clippy is clean, the tests and the kit pass, the
fuzz has 0 newly wrong inputs and 0 panics, and (for a speed change) an
interleaved A/B of a few runs per side shows the gain outside the noise.

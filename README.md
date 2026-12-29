# <img src="https://raw.githubusercontent.com/sskver/fastmd/master/logo/logo.svg" width="40" height="40" align="absmiddle" alt="fastmd logo"> fastmd

fastmd is a markdown to html converter written in rust. it started as a random side project, and it ended up quite a bit faster than i expected. it follows CommonMark 0.31.2, has no dependencies, and all 652 examples from the official spec pass. on my test files the output is byte for byte what `cmark` produces.

you can try it in the browser: [fastmd live](https://static.skver.space/fastmd/) (fastmd compiled to wasm, everything runs on your machine).

## speed

i compared it with pulldown-cmark, since that's the rust one everyone uses (same machine, one pinned core, everything else moved to other cores). pulldown-cmark has an opt-in `simd` feature, so both configurations are in the table:

| in-process      | fastmd  | pulldown-cmark | speedup | pulldown-cmark `simd` | speedup |
|-----------------|---------|----------------|---------|-----------------------|---------|
| posts (44 KB)   | ~17.8us | ~67us          | 3.8x    | ~44us                 | 2.5x    |
| readme (3 KB)   | ~3.2us  | ~8.0us         | 2.5x    | ~7.2us                | 2.2x    |
| spec (205 KB)   | ~239us  | ~597us         | 2.5x    | ~532us                | 2.2x    |
| nasty (58 KB)   | ~5.0ms  | ~1.4ms         | 0.3x    | ~1.6ms                | 0.3x    |

of the real documents the spec file is the slowest per byte, since it's full of entities, references and html blocks. normal prose is closer to the top row.

the nasty one is there to be fair: it's `(\](u)\](u)\](u)[a]` over and over, the slowest thing for fastmd that a random search came up with, and pulldown-cmark is about 3 times faster on it. nobody writes that by accident, and the time still only grows with the size.

on x86-64 the inline scan uses AVX2 when the cpu has it (found at run time) and SSE2 otherwise. on wasm the same scans run on 128 bit simd when the build has it on (`RUSTFLAGS="-C target-feature=+simd128"`), about 1.2 to 2x faster than without. other targets use a plain scalar scan that reads 8 bytes at a time. on a raspberry pi 3 b+ (cortex-a53, no simd path) it was still about 1.5 to 1.7x faster than pulldown-cmark, last measured on 0.2.4 (spec 5.4ms vs 8.4ms, readme 87us vs 147us, posts 0.71ms vs 1.08ms).

on the command line it's ahead of the other converters people reach for, except on the small file, where it ties with md4c. same machine, each corpus repeated 60 times through each tool's CLI, process start and I/O included, best of 5 (`scripts/bench.sh scripts/cbench.sh`):

| on the command line | fastmd | md4c   | cmark  | comrak |
|---------------------|--------|--------|--------|--------|
| spec (12 MB)        | 32ms   | 54ms   | 113ms  | 139ms  |
| posts (2.6 MB)      | 5.9ms  | 8.1ms  | 15ms   | 16ms   |
| readme (187 KB)     | 2.8ms  | 2.7ms  | 3.8ms  | 4.5ms  |

comrak runs with `--unsafe --syntax-highlighting none`, so it does the same job as the others (its cli highlights code blocks by default, which costs it a lot more).

process start and I/O are part of that, which is why the small-file gaps look gentler than the in-process ones.

## using it

```sh
cargo add fastmd
```

```rust
let html = fastmd::to_html("# hello **world**");

let html = fastmd::to_html_opt(src, &fastmd::Options {
    tables: true,       // GFM pipe tables
    tasklists: true,    // GFM task list checkboxes
    footnotes: true,    // GFM footnotes, `[^ref]` and `[^ref]: note`
    single_tilde: true, // `~text~` is strikethrough too, like on github
    autolinks: true,    // GFM autolinks, www.example.com, http:// urls and emails
    safe: true,         // no raw html, no javascript: urls
    front_matter: true, // strip a leading `---` yaml block
});
```

there's also a cli: `fastmd [--gfm] [--safe] [file.md]`, it reads stdin if you don't give it a file (`fastmd --help` has the rest). `nix build` builds it, and `nix develop` gives you a shell with the toolchain.

by default it's plain CommonMark plus `~~strikethrough~~`. everything in the options above is off unless you ask for it, and `--gfm` turns on the five GFM ones at once.

raw html and `javascript:` links pass through by default (same as `cmark --unsafe`), so turn on `safe` if the markdown comes from someone you don't trust. it's not a sanitizer though, it only keeps markup you didn't write out of the page.

## changing the output

two cargo features let you change what comes out. both are off by default and cost nothing until you use them:

```sh
cargo add fastmd --features hooks,events
```

`hooks` calls you at the places most sites want to change: heading ids and anchors, link attributes and rewriting, images (lazy loading, figures, or your own component), a wrapper around tables, code blocks (a highlighter, or a wrapper around the default output) and raw html (a filter). you implement the ones you care about and everything else is written as usual:

```rust
use fastmd::hooks::{to_html_with, Heading, Hooks, Link};

struct Site;
impl Hooks for Site {
    fn heading(&mut self, h: &mut Heading<'_>) {
        let id = h.text().to_lowercase().replace(' ', "-");
        h.set_id(id);
    }
    fn link(&mut self, l: &mut Link<'_>) {
        if l.dest().starts_with("http") {
            l.attr("rel", "noopener");
        }
    }
}

let html = to_html_with(src, &fastmd::Options::default(), &mut Site);
```

`events` is a stream of events like pulldown-cmark's (`Start(Tag)`, `Text`, `End` and so on), for when you want to read or rewrite the document instead of rendering it. it runs about as fast as pulldown-cmark's iterator.

both are new and the api may still change, so treat them as experimental for now. what's missing:

- both: your own block or inline syntax, and source positions
- `hooks`: table cells, inline code and the footnote section
- `events`: autolinks without angle brackets, and the footnote section (the notes arrive where they are defined, the numbering is up to you)

on the same job (give every heading an id and prefix the relative links) `hooks` is about 1.5 to 1.7 times faster than rewriting pulldown-cmark's events. `examples/hooks_blog.rs` does six jobs like that on real posts. the details are in [docs/details.md](docs/details.md).

## how i tested it

mostly by comparing it with cmark on a lot of generated documents. they agree on 99.2 to 99.9% of them, and on 95% of the ones made of broken raw html, where most of the rest are quirks in cmark itself that contradict the spec. the extensions are checked the same way against cmark-gfm: 99.9% or better for tables, task lists, autolinks and one tilde strikethrough, and 99.7% for footnotes on deliberately nasty labels (empty ones, ones with newlines and so on).

on top of that there are 300 regression cases from the bugs i found along the way.

## input you don't trust

a small file shouldn't be able to stall or crash whatever converts it, so the tests also time a long list of nasty inputs. cost grows with the size of the input, and with how deep its lists and quotes nest, up to a cap of 1000 levels. links that reuse one long definition stop expanding at the same limit as in cmark, so the output can't explode that way either. a size limit and a timeout are still a good idea, and so is `safe`. the details are under [limits](docs/details.md#limits).

## more

how releases are cut is in [docs/releasing.md](docs/releasing.md). the long version (how it works, the limits, what's still slow, the few places that use `unsafe`) is in [docs/details.md](docs/details.md). the test kit is in [review/](review/README.md).

## license

mit, see [LICENSE](LICENSE).

# <img src="https://raw.githubusercontent.com/sskver/fastmd/master/logo/logo.svg" width="40" height="40" align="absmiddle" alt="fastmd logo"> fastmd

fastmd is a markdown to html converter written in rust. it started as a random side project, and it ended up quite a bit faster than i expected. it follows CommonMark 0.31.2, has no dependencies, and all 652 examples from the official spec pass. on my test files the output is byte for byte what `cmark` produces.

## speed

i compared it with pulldown-cmark, since that's the rust one everyone uses (`cargo bench`, same machine, nothing else running):

| in-process      | fastmd | pulldown-cmark | speedup |
|-----------------|--------|----------------|---------|
| posts (44 KB)   | ~24us  | ~56us          | 2.3x    |
| readme (3 KB)   | ~4.2us | ~7.4us         | 1.7x    |
| spec (205 KB)   | ~380us | ~560us         | 1.5x    |

the spec file is the worst case for it, since it's full of entities, references and html blocks. normal prose is closer to the 2.3x.

on the command line it's ahead of the other converters people reach for. same machine, each corpus repeated 60 times through each tool's CLI, process start and I/O included, best of 5 (`scripts/bench.sh scripts/cbench.sh`):

| on the command line | fastmd | md4c   | cmark  | comrak |
|---------------------|--------|--------|--------|--------|
| spec (12 MB)        | 40ms   | 54ms   | 112ms  | 132ms  |
| posts (2.6 MB)      | 6.0ms  | 8.2ms  | 15ms   | 16ms   |
| readme (187 KB)     | 2.8ms  | 3.0ms  | 3.8ms  | 4.6ms  |

comrak runs with `--unsafe --syntax-highlighting none`, so it does the same job as the others (its cli highlights code blocks by default, which costs it a lot more).

at these sizes a third of the wall time is process start and I/O, which is why the small-file gaps look gentler than the in-process ones.

## using it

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

there's also a cli: `fastmd [--gfm] [--safe] [file.md]`, it reads stdin if you don't give it a file. `nix build` builds it, and `nix develop` gives you a shell with the toolchain.

by default it's plain CommonMark plus `~~strikethrough~~`, the tables, task lists, footnotes, autolinks and one tilde strikethrough are off unless you ask for them (`--gfm` turns on all of them, or set the options one by one). raw html and `javascript:` links pass through by default (same as `cmark --unsafe`), so turn on `safe` if the markdown comes from someone you don't trust. it's not a sanitizer though, it only keeps markup you didn't write out of the page.

## how i tested it

mostly by comparing it with cmark on a lot of generated documents. they agree on 99.3 to 99.9% of them, and most of the rest are quirks in cmark itself that contradict the spec. tables, task lists, autolinks and one tilde strikethrough are checked the same way against cmark-gfm (99.9% or better on tens of thousands of generated documents, and 100% on the structured ones), and footnotes at 99.5% or better on deliberately nasty label soup (empty labels, labels with newlines and so on). on top of that there are 300 regression cases from every bug i found along the way, timing guards for nasty inputs, and not a single panic in any of the fuzz runs.

## more

how releases are cut is in [docs/releasing.md](docs/releasing.md). the long version (how it works, the limits, what's still slow, the few places that use `unsafe`) is in [docs/details.md](docs/details.md). the test kit is in [review/](review/README.md).

## license

mit, see [LICENSE](LICENSE).

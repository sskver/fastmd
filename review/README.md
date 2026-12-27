# review kit

These are the checks the converter is tested with. Run everything from the repo root.

The tools come from nix: `cargo`, `rustc` and `gcc` for the build, and `python3` and `cmark` 0.31.2 for the checks. Python always runs with `python3 -I` and uses only the standard library.

Each script release-builds the `fastmd` CLI into `target/` first. The inputs and expected outputs live in `review/`, and the code lives in `review/lib/`.

## 1. Golden cases: `review/run_cases.sh`

This replays `review/cases.json`: 300 inputs, including every minimized reproducer found along the way, the 53-case definition/HTML-block matrix and the fuzz regressions.

Each case runs in its own process. Its output is compared with cmark 0.31.2 `--unsafe`, either byte for byte or after the official spec-test normalization. Each case has a `status`:

- `match`: the output must equal cmark's.
- `accepted`: a deliberate difference. The `kind` field says which:
  - `strikethrough`: cmark has no `~~`, so fastmd's `<del>`/`</del>` are mapped back to `~~` before comparing.
  - `cmark_quirk`: the cmark binary contradicts spec 0.31.2 (`<!----->`, `<???>` and similar). The case is checked against `fastmd_expected` instead.
  - `policy`: the documented depth cap. The only requirement is no crash and non-empty output.
- `known_open`: an open review finding. It is reported as XFAIL. If it starts matching cmark, the runner reports XPASS: change it to `match`.

**Pass** means the script exits 0: no FAIL and no CRASH.

Each failure prints its id, the finding it belongs to, the input, and a unified diff of expected against actual output.

To refresh the expected outputs from cmark:

```
nix shell nixpkgs#python3 nixpkgs#cmark -c python3 -I review/lib/regen_expected.py review/cases.json
```

## 1b. Flanking: `review/flanking.sh`

This asks cmark and fastmd about every Unicode code point: is it punctuation, whitespace or neither next to a `*`? **Pass** means 0 differ. The table in `src/inline/punct_table.rs` comes from `python3 -I review/lib/flanking.py --table cmark`, so run that again if a new cmark moves to a newer Unicode.

## 2. Differential fuzz: `review/fuzz.sh [BASE_COMMIT]`

This uses the review's generators and seeds: 1, 2, 3, 7, 8, 11, 12, 13, 31 (lists and definitions), 51 (raw-HTML constructs) and 71 (forward references with HTML blocks and containers). The same seed gives the same 4000 inputs the review measured.

For each set it prints:
- normalized agreement with cmark;
- agreement with `~~` inputs excluded;
- panics and aborts.

With `BASE_COMMIT` it also builds that commit (via `git archive` into a temp directory, with its own target dir). It then lists every input HEAD gets wrong that the base got right. The first `FUZZ_MIN` of those (default 3) per set are minimized.

**Pass** means 0 newly-wrong inputs and 0 panics.

Options:
- `FUZZ_N=500` gives a quick run.
- `FUZZ_SETS=seed71-fwd,seed31-defs` runs only some sets.

A full run spawns cmark and fastmd about 44,000 times each, plus 44,000 more base runs when a base commit is given. That takes minutes.

## 2b. GFM extensions: `review/fuzzgfm.sh`

The same idea against cmark-gfm. Tables and task lists by default, and `GFM_EXT=table,tasklist,footnotes,autolink,strikethrough` turns everything on, on both sides, and adds generators for each. Inputs where plain fastmd and plain cmark-gfm already differ are skipped, because cmark-gfm follows spec 0.29. The expected agreement per set and the known differences are in `docs/details.md`. Options: `FUZZ_N`, `FUZZ_MIN`.

## 2c. Tab and non-ASCII fuzz: `review/utf8fuzz.sh`

Random lines made of tabs, container markers and multibyte characters, converted in plain, `--gfm` and `--safe` mode. **Pass** means every output is valid UTF-8 and nothing crashes. This is the check that catches a block offset landing inside a character. Options: `FUZZ_N`, `FUZZ_SEEDS`. `DEBUG=1` runs a debug build, where `render.rs` asserts that every block line starts and ends on a character boundary.

## 3. Pathological inputs: `review/patho.sh`

This covers every slow or crashing shape found so far. Each shape is converted by the CLI in a subprocess on the normal 8 MB main-thread stack. The recursion shapes run a second time with a 2 MB stack, the size of a typical worker thread.

Each shape is timed at n and 2n, best of 3. A flagged row is re-timed with best of 5 before it counts. The flags are:

- `CRASH`: a signal, abort, panic or timeout.
- `GROWTH`: the 2n/n ratio is over the shape's cap. The cap is 3.0 for linear shapes; quadratic growth would be about 4.
- `SLOW`: the time at 2n is over a generous absolute bound.

Some shapes that used to be slow are still marked `known`, so they don't fail the run. None of them is over its cap today (`known open hits: 0`). Use `PATHO_STRICT=1` to make them fail too.

**Pass** means `unexpected: 0`.

The ratios are fairly robust under some load. On a fully busy machine, though, linear shapes can measure above 3x: re-run it on an idle machine before believing a GROWTH flag.

## 4. Comment-only guard: `review/lib/codeonly.py`

```
git archive HEAD | tar -x -C /tmp/base            # before editing
python3 -I review/lib/codeonly.py /tmp/base .     # after
```

Exit 0 means every `.rs` file has the same code once comments and whitespace are dropped (string, char and raw-string aware), so a comment-only edit can be proven to change no code.

All scripts run from the repo root and work in `nix develop` (python3 and cmark 0.31.2 are in the dev shell) or anywhere with `nix`.

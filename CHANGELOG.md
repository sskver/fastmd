# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.2.10](https://github.com/sskver/fastmd/compare/v0.2.9...v0.2.10) - 2026-12-29

### Fixed

- reference labels of 999 and 1000 bytes, the limit counted the brackets

## [0.2.9](https://github.com/sskver/fastmd/compare/v0.2.8...v0.2.9) - 2026-12-29

### Performance

- simd scans on wasm with simd128

## [0.2.8](https://github.com/sskver/fastmd/compare/v0.2.7...v0.2.8) - 2026-12-27

### Fixed

- the command line tool reports bad input and options instead of panicking, and has --help and --version
- links before a bracket that is no label, byte order marks, and footnote labels before a reference

### Performance

- find the end of html comments and script, style and pre blocks with the simd search

### Test

- move the html block test out of the way of the other branch

## [0.2.7](https://github.com/sskver/fastmd/compare/v0.2.6...v0.2.7) - 2026-12-27

### Fixed

- attribute names in raw html may hold dots
- email autolinks follow the spec's address pattern
- take what counts as punctuation next to emphasis from cmark, combining marks are not
- find the first match of a link by search, links with emphasis inside were quadratic
- keep emphasis matching linear over dropped tildes and over links
- keep the autolink and backtick searches linear, and open code spans with 1000 backticks at most like cmark
- use a randomly keyed hash for link definitions and footnotes
- cap what reference links may expand to at cmark's limit
- walk nested images in the events api without recursion, a deep chain overflowed the stack

### Performance

- scan a table row once, without a copy or an allocation of its own
- copy whole runs when rewriting CRLF and NUL instead of a byte at a time

### Test

- lower the floor of the timing guard, fast ci machines finish some rows in under 300us
- lower the floor of the timing guard, fast ci machines finish some rows in under 300us
- the CRLF and NUL rewrite against a plain replace
- emphasis next to combining marks, email autolinks, dotted attributes, and every code point against cmark
- pin the hostile inputs and the new limits
- time the one line ordered chain at 3x the size, it was too fast to measure

## [0.2.6](https://github.com/sskver/fastmd/compare/v0.2.5...v0.2.6) - 2026-12-27

### Performance

- read a fence's info string from the source when there is nothing to decode
- classify 32 bytes at a time when escaping html and take the hits from the mask
- escape the contiguous lines of a code block in one call instead of one per line
- scan 4 to 15 byte slices with two overlapping loads instead of a byte loop
- reject non-fences early, scan plain spans once, and specialize html escaping on the decode mode

### Test

- is_plain against the byte loop, and short slices with a needle in each load

## [0.2.5](https://github.com/sskver/fastmd/compare/v0.2.4...v0.2.5) - 2026-12-04

### Fixed

- clippy sliced_string_as_bytes in the email hook
- check the 4 GiB limit after normalization in events, drop the unreachable email arm
- cap definition labels at 1000 bytes like cmark, drop the stale safe-mode note in safety tests
- the link hook sees extended email autolinks
- events honor Options::safe like the html path

## [0.2.4](https://github.com/sskver/fastmd/compare/v0.2.3...v0.2.4) - 2026-12-04

### Performance

- scan 8 bytes at a time in the non-x86 simd_find fallback
- scan inline text with an avx2 nibble lookup, escape code spans in one pass, skip escaping clean text
- render multi-line paragraphs straight from the source when their lines are contiguous
- skip ahead with simd in link destinations and backslash unescaping

## [0.2.3](https://github.com/sskver/fastmd/compare/v0.2.2...v0.2.3) - 2026-12-04

### Added

- read hook context values through &self, and note that hooks and events are experimental
- let an image hook replace the whole element
- replace hooks for code blocks and raw html, with the default output available to wrap
- decorate hooks for headings, links, images and tables behind the hooks feature
- prototype an event stream and fixed-point hooks behind cargo features, to compare them

### Performance

- store short event text inline, reuse scratch buffers and borrow fence info strings in the event stream

### Test

- compare the same streamed job through hooks, fastmd events and pulldown-cmark

## [0.2.2](https://github.com/sskver/fastmd/compare/v0.2.1...v0.2.2) - 2026-12-02

### Added

- parse blocks the way cmark does, with tables, task lists and footnote definitions as hooks, closer to cmark-gfm

### Fixed

- take the first word of a code fence info string after decoding it, as cmark does
- no whitespace between a definition label and its colon
- a lazy continuation line after a half consumed tab no longer starts inside a character
- check the 4 GiB limit after NUL expansion

### Performance

- close a top-level atx heading on its own line, and take indented lines inside a top-level fence without the container walk
- fast paths for plain prose, blank and fenced code lines at the top level, and reuse of the node arrays between documents

## [0.2.1](https://github.com/sskver/fastmd/compare/v0.2.0...v0.2.1) - 2026-12-01

### Performance

- sweep paragraphs for autolink triggers with AVX2 when the cpu has it, behind a cheaper filter
- skip quiet stretches of text 32 bytes at a time in the autolink sweep and finish its tail in one pass

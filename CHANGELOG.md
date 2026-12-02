# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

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

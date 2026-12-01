# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.2.1](https://github.com/sskver/fastmd/compare/v0.2.0...v0.2.1) - 2026-12-01

### Performance

- sweep paragraphs for autolink triggers with AVX2 when the cpu has it, behind a cheaper filter
- skip quiet stretches of text 32 bytes at a time in the autolink sweep and finish its tail in one pass

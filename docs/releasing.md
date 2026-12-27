# releasing

releases are cut by [release-plz](https://release-plz.dev) from the commit
messages on `master`.

- a push to `master` opens (or updates) a pull request that bumps the version
  in `Cargo.toml` and adds the changes to `CHANGELOG.md`. the bump follows the
  commit prefixes: `feat:` for a feature, `fix:` for a bug fix, `perf:` for a
  speed-up, and a `!` after the prefix (`feat!:`) or a `BREAKING CHANGE:` footer
  for a breaking change. `chore:`, `ci:`, `docs:` and `refactor:` commits are
  left out of the changelog, `test:` commits are listed under "Test"
- merging that pull request publishes the crate to crates.io, tags the release
  as `vX.Y.Z` and creates a GitHub release
- publishing uses crates.io trusted publishing (the `release.yml` workflow and
  the `release` environment), so no token is stored in the repository

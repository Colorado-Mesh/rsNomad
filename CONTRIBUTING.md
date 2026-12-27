# Contributing to rsNomad

Thanks for helping improve rsNomad. This document explains how to report problems,
propose changes, and meet the project's contribution requirements.

## Where to start

- **Bugs and feature requests:** open an issue using the templates in
  [Issues](https://github.com/Colorado-Mesh/rsNomad/issues). Include the commit or
  version, OS, and the NomadNet client you tested against.
- **Security vulnerabilities:** do **not** open a public issue. Follow
  [SECURITY.md](SECURITY.md) to report privately.
- **Questions and design discussions:** use Issues; link to the files or behavior you
  are asking about.
- **Good first tasks:** issues labeled `good first issue` or `help wanted` are scoped
  for new contributors.

## Development setup

rsNomad builds against a sibling [rsReticulum](https://github.com/ratspeak/rsReticulum)
checkout at the reference pinned in `.github/workflows/ci.yml` (`RSRETICULUM_REF`).
See the README "Build It" section for the directory layout. A typical workspace is:

```text
colorado-mesh-src/
|-- rsReticulum/
`-- rsNomad/
```

Required tooling:

- Rust stable (MSRV 1.89, Rust 2024 edition; see `rust-toolchain.toml`)
- `rustfmt` and `clippy` components
- `pkg-config` on Linux

Useful commands (run from the rsNomad checkout):

```bash
cargo build --workspace
cargo test --workspace --locked
cargo fmt -p nomad-core -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo doc -p nomad-core --no-deps --open
cargo deny check
cargo llvm-cov --workspace --locked --summary-only   # coverage (optional locally)
scripts/check-spdx.sh                               # license headers
```

## Coding standards

- Follow `rustfmt` formatting and keep `clippy` clean with `-D warnings`.
- Do not add `unsafe` without a `// SAFETY:` comment explaining why the invariants
  hold. Prefer safe Rust; the crate forbids `unsafe_op_in_unsafe_fn` and denies
  `clippy::undocumented_unsafe_blocks`.
- New source files must begin with:

  ```rust
  // SPDX-License-Identifier: AGPL-3.0-or-later
  // Copyright (c) rsNomad contributors
  ```

- Public items should have rustdoc comments describing behavior, limits, and errors.
- Keep filesystem, request, ACL, and CGI changes conservative and covered by tests.
- Do not commit credentials, private keys, generated binaries, or logs containing
  secrets.

## Contribution requirements

- Keep pull requests focused; unrelated refactors belong in a separate PR.
- **Tests:** add or update automated tests for new or changed behavior. Bug fixes
  should include a regression test.
- **Docs:** update `README.md` and the docs (`ARCHITECTURE.md`, `THREAT_MODEL.md`,
  `SECURITY.md`, `docs/RELEASE.md`) when behavior or interfaces change.
- **Compatibility:** Python NomadNet 1.5.2 and Reticulum 1.6.2 are the reference
  behaviors. Document any intentional difference in the README or changelog.
- **Security:** changes touching path resolution, ACLs, CGI, media conversion, or
  request decoding should call out the trust-boundary impact in the PR description.
- **DCO:** every commit must be signed off certifying you are legally authorized to
  contribute it under the project license (AGPL-3.0-or-later):

  ```bash
  git commit -s
  ```

  This appends `Signed-off-by: Name <email>` to the commit message. CI checks that
  every commit in a pull request carries a matching sign-off.

## Tests and CI

CI runs on Linux, macOS, and Windows. Required checks include formatting, Clippy,
unit/integration tests with `--locked`, `cargo audit`, `cargo deny`, SPDX header
checking, DCO sign-off, CodeQL analysis, and secret scanning. Coverage and short
fuzz smoke runs are reported on every push/PR.

Run the full test suite locally before opening a PR:

```bash
cargo fmt -p nomad-core -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

Coverage is measured with `cargo llvm-cov`; CI enforces a floor of 80% lines and
regions (the current baseline is about 84%). Upload the LCOV report with
`cargo llvm-cov --workspace --locked --lcov --output-path lcov.info`.

### Fuzzing

`fuzz/` contains cargo-fuzz targets for request/media decoding, route validation,
Micron sanitization, and media conversion. They require a nightly toolchain:

```bash
cargo install cargo-fuzz --version 0.13.2 --locked
cd fuzz
cargo +nightly fuzz list
cargo +nightly fuzz run decode_request_fields -- -max_total_time=60
```

Seed corpora live under `fuzz/corpus/<target>/`; crashes are written to
`fuzz/artifacts/<target>/` (git-ignored). CI runs a short smoke pass over every
target. Add regression tests for any crash before fixing it.

## Code review

Every change is reviewed by at least one maintainer other than the author before it
is merged. Reviewers check:

- correctness and tests for the change;
- compatibility with NomadNet/Reticulum behavior;
- path, ACL, CGI, and input-validation safety;
- documentation accuracy and no secret leakage;
- adherence to the coding standards above and [THREAT_MODEL.md](THREAT_MODEL.md).

Reviews are conducted in the pull request. Address review comments or explain why a
change is safe before merging; required CI checks must pass.

See [GOVERNANCE.md](GOVERNANCE.md) for roles and decision-making, and
[CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) for participation expectations.

## License

By contributing, you agree that your contributions are licensed under the
GNU Affero General Public License v3.0 or later (see [LICENSE](LICENSE)).

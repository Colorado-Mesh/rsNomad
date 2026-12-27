# Support

## Getting help

- **Bugs and feature requests:** open an issue at
  [Colorado-Mesh/rsNomad/issues](https://github.com/Colorado-Mesh/rsNomad/issues).
  Include the commit/version, OS, rustc version, and relevant NomadNet/Reticulum peer
  details.
- **Security reports:** follow [SECURITY.md](SECURITY.md) — never post exploit details
  publicly.
- **Questions about usage:** issues are the supported channel. Include a minimal
  reproduction or code snippet where possible.

## Supported versions

rsNomad is pre-1.0. Only the latest `main` branch and the latest tagged `0.x` release
are supported. Older releases do not receive backports; upgrade to the latest release.

End-of-life policy: when a new release supersedes an older `0.x` release, the older
release is considered end-of-life at that point (no further security or bug fixes).
Security fixes are shipped in the next release on `main`.

## Dependencies

- Direct and transitive Rust dependencies are pinned in `Cargo.lock` and built with
  `--locked` in CI and releases.
- Dependencies (including GitHub Actions pins) are updated manually by maintainers
  through reviewed pull requests; no automated dependency-PR bot is configured.
- Every change is checked by `cargo audit` and `cargo deny` (advisories, licenses per
  `deny.toml`, bans, and source allowlisting). Reticulum path dependencies are pinned
  by commit in CI/release workflows.
- Advisories that are not exploitable in rsNomad's usage are documented with rationale
  in [VEX.md](VEX.md) (for example the curve25519-dalek AVX-512 nightly-backend
  advisory in `.cargo/audit.toml`). All other advisories block CI.
- License policy: dependencies must be FLOSS-compatible with AGPL-3.0-or-later
  distribution; see `deny.toml`.

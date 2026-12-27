# Changelog

All notable changes to rsNomad are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Project documentation: `CONTRIBUTING.md`, `SECURITY.md`, `CODE_OF_CONDUCT.md`,
  `GOVERNANCE.md`, `ARCHITECTURE.md`, `THREAT_MODEL.md`, `SUPPORT.md`,
  `docs/RELEASE.md`, and this changelog.
- CI security and quality gates: `cargo deny` policy, CodeQL analysis, gitleaks
  secret scanning, DCO sign-off check, SPDX header check, coverage reporting, and
  fuzz smoke runs.
- Release supply-chain artifacts: SHA-256 checksums, CycloneDX SBOM, and GitHub
  build-provenance attestations.
- SPDX license and copyright headers on all source files; documented `unsafe`
  invariants; workspace lints for undocumented `unsafe`.

## [0.1.0] - Unreleased

### Added

- Static `/page/...` and `/file/...` hosting over Reticulum Links on aspect
  `nomadnetwork.node`, with NomadNet 1.5.2-compatible responses.
- `/media` WebP serving with PNG/JPG/JPEG/BMP/GIF/TIFF to WebP conversion and a
  clearable conversion cache (in-memory LRU by default; opt-in embedder-owned disk
  root).
- `.allowed` identity-hash ACLs and opt-in Unix CGI/executable pages with a cleared
  environment, timeout, and output caps.
- Client request helpers (page/file/media builders, timeout stages, filename
  metadata) and MessagePack form/media payload codecs with size and depth limits.
- Node announces with UTF-8 display names, startup/periodic/transport reannounce.
- Path safety (traversal/symlink rejection, size and component caps), bounded
  request handling with in-flight and rate limits, and default/404/not-allowed
  Micron pages.

[Unreleased]: https://github.com/Colorado-Mesh/rsNomad/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/Colorado-Mesh/rsNomad/releases/tag/v0.1.0

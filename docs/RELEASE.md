# Release Process

rsNomad uses [Semantic Versioning](https://semver.org/). Releases are tagged
`vMAJOR.MINOR.PATCH` (pre-releases may add a suffix such as `-rc.1`). The tag must
match the workspace version in `Cargo.toml` (and the `nomad-core` entry in
`Cargo.lock`).

## Cutting a release

1. Update `CHANGELOG.md`: move `Unreleased` items under the new version with the date
   and a human-readable summary (what changed and upgrade impact). Mention any fixed
   publicly known vulnerabilities, even if they only affected dependencies.
2. Update `version` in `[workspace.package]` (`Cargo.toml`) and refresh `Cargo.lock`.
3. Commit, open a PR, and wait for required CI checks to pass and a maintainer to
   approve.
4. Create and push an annotated tag on the release commit:

   ```bash
   git tag -a v0.1.0 -m "rsNomad v0.1.0"
   git push origin v0.1.0
   ```

5. The `Release` workflow (`.github/workflows/release.yml`) validates the tag against
   the crate version, builds the release library on Linux/macOS/Windows, stages source
   archives, and publishes a GitHub release with the assets below.

A maintainer may also run the workflow via `workflow_dispatch` for a new tag name that
matches a pushed tag.

## Release artifacts

Each release contains, per platform (`linux-x86_64`, `macos`, `windows-x86_64`):

- `rsNomad-<tag>-<platform>.tar.gz` or `.zip` — source tree including `LICENSE`,
  `README.md`, `Cargo.toml`, `Cargo.lock`, and `crates/`.

And shared assets:

- `SHA256SUMS` — SHA-256 hashes of every archive.
- `rsNomad-<tag>-sbom.cdx.json` — CycloneDX software bill of materials.
- `LICENSE` and `README.md` alongside the archives.
- GitHub build-provenance attestations for the archives (Sigstore bundles stored in
  GitHub's attestation store).
- GitHub release notes generated from the tag, supplemented by the changelog entry.

## Verifying a release

### Checksums

`SHA256SUMS` lists every release asset, so a plain `sha256sum -c SHA256SUMS`
requires all of them to be present. To verify only the assets you downloaded
(ignoring missing ones), or a single archive:

```bash
# Linux: verify all downloaded assets, ignoring those not downloaded
sha256sum --ignore-missing -c SHA256SUMS

# Any platform: verify one archive by filtering its checksum line
grep 'rsNomad-v0.1.0-linux-x86_64.tar.gz$' SHA256SUMS | sha256sum -c -
# macOS (shasum):
grep 'rsNomad-v0.1.0-linux-x86_64.tar.gz$' SHA256SUMS | shasum -a 256 -c -
```

### Authenticity and author identity

Release archives are attested via GitHub Actions OIDC
(`actions/attest-build-provenance`), which binds each archive to this repository, the
release workflow, the commit, and the tag. No long-lived private signing key is kept
in the repository or on the distribution site.

```bash
gh attestation verify rsNomad-v0.1.0-linux-x86_64.tar.gz \
  --repo Colorado-Mesh/rsNomad
```

The command shows the signing workflow, commit SHA, and trigger. Confirm the
workflow is `.github/workflows/release.yml` on the expected tag/commit before trusting
an artifact. The provenance can also be viewed in the repository's GitHub Actions
attestations page or via `gh attestation download`.

### Source and license

Verify the tag/commit in git (`git verify-tag` when tags are signed by maintainers).
Building from source requires the sibling rsReticulum checkout at the revision pinned
in `.github/workflows/release.yml` (`RSNOMAD_RSRETICULUM_REF`; currently
`ab56eac998d02d86fa5b0dab75bc786767972120`), because Cargo resolves the `../rsReticulum`
path dependencies from the repository root:

```bash
git clone https://github.com/ratspeak/rsReticulum ../rsReticulum
git -C ../rsReticulum checkout ab56eac998d02d86fa5b0dab75bc786767972120
cargo build --workspace --release --locked
```

If a newer release pinned another rsReticulum revision, use the value from
`RSNOMAD_RSRETICULUM_REF` in that release's workflow file. The `LICENSE` file
(AGPL-3.0-or-later) is included in every archive and alongside the release assets.

## Supply-chain and secrets policy

- GitHub Actions are pinned by full commit SHA.
- Workflow permissions follow least privilege: read-only by default; the release
  publish job requests `contents: write`, `attestations: write`, and `id-token: write`
  only for publishing and attestation.
- `workflow_dispatch` inputs are validated against the semver tag pattern and the
  crate version before building.
- No long-lived signing keys or credentials are stored in the repository. Release
  builds use the automatic `GITHUB_TOKEN`/OIDC; any future secret must be scoped to
  the release environment and rotated when maintainers change.
- Builds use `--locked`, the pinned Rust toolchain, and path remapping (`RUSTFLAGS`)
  to improve reproducibility. Source archives contain no generated binaries.

## Reproducible builds

Release builds set `--remap-path-prefix` for the workspace and pinned sibling
dependency paths and build with `--locked`. Fully bit-identical rebuilds of Rust
`rlib` metadata are not yet verified across machines; treat the checksums and
attestations as the integrity and provenance mechanism until a reproducible-build
check is added.

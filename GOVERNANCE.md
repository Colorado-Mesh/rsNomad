# Governance

rsNomad is a small, maintainer-led project hosted in the
[Colorado-Mesh](https://github.com/Colorado-Mesh) organization. It may move to the
Ratspeak organization in the future; this document describes how the project makes
decisions and who is responsible for what.

## Roles and responsibilities

| Role | Who | Responsibilities |
| --- | --- | --- |
| Maintainers | Joey Stanford ([@rinchen](https://github.com/rinchen)), zevaryx ([@zevaryx](https://github.com/zevaryx)) | Review and merge changes, cut releases and tags, triage issues, respond to security reports, manage repository settings and access, maintain documentation |
| Security responders | Maintainers | Triage private vulnerability reports, coordinate fixes and disclosure, maintain `SECURITY.md`, `THREAT_MODEL.md`, and `VEX.md` |
| Contributors | Anyone | Report issues, propose pull requests, add tests and docs, participate in review |

Current maintainers are those with write/admin access to
[Colorado-Mesh/rsNomad](https://github.com/Colorado-Mesh/rsNomad). Contact details are
available from their git commit metadata; security reports should use GitHub private
vulnerability reporting as described in [SECURITY.md](SECURITY.md).

## Decision making

- Technical decisions are made by rough consensus among maintainers in the relevant
  issue or pull request.
- A pull request is merged after at least one maintainer other than the author
  approves it and required CI checks pass.
- If maintainers disagree and cannot reach consensus, the change is not merged until
  a documented compromise or an explicit maintainer majority decision is recorded in
  the issue or pull request.
- Significant user-visible or security-relevant changes are described in
  `CHANGELOG.md`; roadmap changes are recorded in `ROADMAP.md`.

## Access and permissions

- Repository admin, release, and organization access is limited to maintainers.
- New collaborators start with the lowest permissions needed (read/triage); write or
  admin access is granted by a maintainer after review of their contributions, with
  the change confirmed by another maintainer.
- Maintainers are expected to use two-factor authentication on GitHub and to keep
  credentials out of the repository and CI logs.
- Access review: repository access and secrets are reviewed when maintainers change
  and at least annually.

## Continuity

At least two maintainers hold repository/release access so that issues can be
triaged, pull requests reviewed and merged, and releases published if one maintainer
is unavailable. Release artifacts are built by GitHub Actions; no individual holds an
irreplaceable long-lived signing key (release provenance uses GitHub OIDC
attestations). See [docs/RELEASE.md](docs/RELEASE.md).

## Changes to this document

Changes to governance are proposed as a pull request and approved by the existing
maintainers.

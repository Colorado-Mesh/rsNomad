# Security Policy

rsNomad is a library for serving Nomad Network pages, files, and media over Reticulum
Links. We take reports about its protocol handling, filesystem access, ACLs, CGI
execution, and media conversion seriously.

## Supported versions

| Version | Supported |
| --- | --- |
| `main` branch | Yes |
| latest `0.x` release | Yes |
| older `0.x` releases | No (pre-1.0; upgrade to the latest release) |

Security fixes are made on `main` and included in the next release. Until 1.0 there
are no backport branches; users should track the latest release.

## Reporting a vulnerability

**Do not report security vulnerabilities in public issues, pull requests, or
discussions.**

Use GitHub's private vulnerability reporting:

1. Open the repository's [Security tab](https://github.com/Colorado-Mesh/rsNomad/security)
   and choose **Report a vulnerability** (GitHub Security Advisory).
2. Include: affected commit/version, the route or API involved, a description of the
   impact, reproduction steps or proof of concept, and any suggested fix.
3. If GitHub Advisories are unavailable, contact the maintainers listed in
   [GOVERNANCE.md](GOVERNANCE.md) privately using the email addresses in their git
   commit metadata. Do not include exploit details in a public channel.

Please give us a chance to fix the issue before public disclosure.

## Response process

- We aim to acknowledge every report within **14 days**.
- We triage, confirm impact, and agree a disclosure timeline with the reporter.
- Fixes are developed privately in a security advisory and released with notes in
  [CHANGELOG.md](CHANGELOG.md).
- Public disclosure happens when a fix is available or a mutually agreed deadline
  (normally 90 days) is reached.
- We credit reporters in the advisory and changelog unless they request anonymity.

## Remediation expectations

- Critical and high-severity vulnerabilities, and exploitable dependency advisories,
  are addressed before or in the next release, and promptly after confirmation.
- Medium-severity issues are fixed in the next appropriate release; we do not leave
  publicly known medium-or-higher vulnerabilities unpatched for more than 60 days.
- Static-analysis (CodeQL, Clippy) findings of medium or higher severity are fixed
  after confirmation; low-severity findings are fixed or explicitly justified.
- Dependency advisories that are not exploitable in rsNomad's usage are recorded with
  a justification in [VEX.md](VEX.md) (for example the `RUSTSEC-2026-0620` ignore in
  `.cargo/audit.toml`). Anything else blocks CI.

## Security requirements and design

What users can and cannot expect from rsNomad, the assets and trust boundaries, and
the mitigations already in the code are documented in
[THREAT_MODEL.md](THREAT_MODEL.md). In short:

- Remote peers are untrusted; request paths, payloads, sizes, and MessagePack depth
  are validated and bounded.
- Content directories (`pages/`, `files/`) are trusted local storage; operators must
  not make them writable by untrusted local users.
- `.allowed` ACLs are enforced before serving or executing content.
- Executable pages/CGI are opt-in (`allow_executable_pages = false` by default),
  Unix-only, run without a shell, with a cleared environment, a timeout, and capped
  output. They run with the host process's privileges and must be trusted; this
  hardening is not a sandbox, and isolating untrusted scripts requires external
  controls such as a separate OS user or container.
- Cryptographic protocols and primitives are provided by rsReticulum/`rns-crypto`;
  rsNomad implements no custom cryptography and stores no passwords.

## Secrets and credentials

Do not commit credentials, API keys, tokens, private keys, or `.env` files. The
repository ignores common secret file patterns and runs secret scanning (gitleaks) in
CI. Release jobs use short-lived GitHub OIDC tokens for provenance attestations and
store no long-lived signing key in the repository; see
[docs/RELEASE.md](docs/RELEASE.md). If you believe a credential was committed,
report it privately as above so it can be removed and rotated.

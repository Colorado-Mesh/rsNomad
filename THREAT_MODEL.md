# Threat Model and Security Requirements

This document states what users and embedders can and cannot expect from rsNomad's
security, the assets and trust boundaries, the attack surface, and how common
implementation weaknesses are addressed. It is the project's security requirements
and assurance-case reference.

## Scope and security requirements

rsNomad is an embeddable hosting library, not a full node application. It is
expected to:

- serve only content under the configured `pages/` and `files/` roots, enforcing
  `.allowed` ACLs before content is served or executed;
- reject malformed, oversized, or traversal-style remote input without crashing,
  panicking, or exhausting memory;
- treat remote peers as untrusted and the local content directories as trusted
  operator-managed storage;
- keep optional CGI/executable pages disabled by default; when enabled, run them
  as server-side scripts with the host process's privileges and user account, so
  scripts must be trusted operator content. Clearing the environment, timeouts,
  and output caps are hardening, not a security sandbox; isolating untrusted
  scripts requires external controls (separate OS user, container, or similar);
- delegate cryptography and transport identity to rsReticulum/`rns-crypto`.

It does **not** promise to: protect content from a local user who can write to the
content directories, provide authorization beyond identity-hash allowlists, protect
against a compromised host or dependency, sandbox CGI scripts that the operator
chooses to enable, or replace transport-layer security (provided by Reticulum).

## Assets

- Served pages, files, and media; confidentiality of `.allowed`-restricted content.
- Integrity of content files and the media conversion cache.
- The embedding process (memory, CPU, file descriptors, child processes).
- Reticulum identity/destination keys and Link secrets (owned by rsReticulum; rsNomad
  only uses identity APIs and never writes private keys).
- Release artifacts and repository integrity.

## Trust boundaries and actors

```text
 untrusted remote peer  --(Reticulum encrypted Link)-->  NomadNode handler
                                                           | trusted local filesystem
                                                           v
                                                   pages/, files/, embedder cache root
```

- **Remote peer:** untrusted. Controls Link requests, route strings, MessagePack
  payloads, and media request paths.
- **Embedder/operator:** trusted. Chooses content roots, disk cache location, enables
  CGI, configures limits, and controls local filesystem permissions.
- **Content directories:** trusted local storage. Operators must ensure they are not
  writable by untrusted local users (documented in README).
- **CGI children:** untrusted output; are given a cleared/sanitized environment, no
  shell, bounded runtime, and bounded stdout.

## Attack surface and mitigations

| Surface | Threat | Mitigation |
| --- | --- | --- |
| Route/path handling | Traversal (`..`), absolute paths, symlink escape, NUL/control chars, hidden/`.allowed` file disclosure | `paths` validation (allowed characters, component/length caps, rejects `..`, `.`, root/prefix, symlinks via component-wise `symlink_metadata` and canonical containment); hidden and `*.allowed` names are never served or listed |
| Request decoding | Deeply nested or huge MessagePack, memory exhaustion | Body size cap (64 KiB), field count cap (64), key/value size caps, decode depth cap (8), non-map/invalid input yields empty/error |
| Page/file serving | Oversized reads / resource exhaustion | Default page cap 512 KiB, file/media cap 32 MiB, bounded synchronous reads, fixed list cap (10,000 entries) |
| Concurrency | Request floods, slow handlers | In-flight request budget (default 8) and fixed-window rate limit (default 60 / 10 s); handler performs bounded work on the link event loop |
| Media | Decompression bombs, CPU/memory spikes, cache poisoning, cache path escape | Input size capped by storage limit (32 MiB default); conversion downscales output to a configurable max dimension (default 1200 px, 0 disables downscaling) with configurable quality (default 85); native WebP bypasses conversion; cache keyed by source SHA-256+params, LRU limits (256 entries / 192 MiB), disk root must be embedder-owned and never under content roots. No separate decoder allocation cap is enforced beyond the encoded input size limit |
| ACL `.allowed` | Unauthorized disclosure, allowlist file exposure | Parsed as 32-hex identity hashes; missing companion allows; paths ending `.allowed` blocked; ACL evaluated before serving or CGI |
| CGI / executable pages | Untrusted script code, command injection, environment leakage, runaway process | Off by default (`allow_executable_pages`), Unix-only, runs with host privileges (scripts must be trusted), no shell (direct `Command`), cleared env with sanitized `PATH`, ~10 s timeout with process-group kill, stdout capped to page limit, stderr discarded. Not an OS sandbox; isolation requires external controls |
| Announce | Oversized/untrusted display name | UTF-8 name capped at 256 bytes, sanitized Micron text interpolation (128 chars); announces stamped by rsReticulum |
| Embedded content in errors | Markup injection in Micron | `micron::sanitize_micron_text` escapes/removes control and Micron-active characters before interpolation |
| Dependencies | Vulnerable crates, unexpected licenses | `Cargo.lock` committed, `cargo audit` + `cargo deny` in CI, reviewed manual dependency updates, non-exploitable advisories documented in `VEX.md` |
| Source/release supply chain | Malicious commits, leaked secrets, tampered artifacts | DCO sign-off, required CI checks, CodeQL, gitleaks secret scan, SPDX headers, SHA-256 checksums, CycloneDX SBOM, GitHub OIDC build-provenance attestations |

## Secure design principles applied

- **Least privilege / opt-in dangerous features:** CGI off by default; env cleared;
  disk cache opt-in and embedder-owned.
- **Defense in depth:** route validation, path resolution, ACL, and storage checks are
  separate layers; CGI re-checked by ACL first.
- **Bounded resources:** explicit constants for bytes, entries, depth, path
  components, in-flight requests, and cache sizes.
- **Safe defaults:** native memory-safe Rust, no `unsafe` except two small documented
  FFI/system calls (`killpg`, `utimes`), `forbid(unsafe_op_in_unsafe_fn)`, and
  Clippy `undocumented_unsafe_blocks`.
- **Complete mediation:** hidden and allowlist files are rejected during validation so
  no route can serve them.
- **Fail closed on escapes:** any canonical path outside the root or symlink component
  returns `PathTraversal`.

## Assumptions and residual risks

- Content roots and the embedder-owned disk cache are trusted local storage; an
  attacker with filesystem write access can alter served content and the cache.
- Hard links inside the same volume are treated as ordinary content (not rejected).
- CGI is intentionally powerful: enabling `allow_executable_pages` executes local
  executable content with the host process's privileges. The runner is hardened
  (cleared environment, timeout, output cap) but is not a sandbox; scripts must be
  trusted, and isolating untrusted scripts requires external controls such as a
  dedicated OS user or container. Operators are responsible for what they place in
  `pages/`.
- Media conversion depends on the `image` crate's decoders; vulnerabilities there are
  dependency advisories tracked by `cargo audit`/`cargo deny`.
- Reticulum Link encryption, identity handling, and stamping are provided by
  rsReticulum/`rns-crypto`; rsNomad does not implement or re-audit those primitives.
- This crate currently has no independent third-party security review.

## Cryptography and authentication

- No custom cryptography and no password storage. The crate uses SHA-256 (through
  `rns-crypto`) for route hashes and cache keys, and delegates all transport/identity
  cryptography to rsReticulum.
- Access control is identity-hash allowlisting via `.allowed` files, relying on the
  authenticated identity provided by Reticulum Links.
- No TLS is used directly by this crate.

## Security review and maintenance

Security-relevant changes are reviewed like all code (see `CONTRIBUTING.md`) with
attention to the boundaries above. Dependency and static-analysis findings are
handled as described in `SECURITY.md`; this document is updated when the design or
trust boundaries change.

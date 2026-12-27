# Vulnerability Exploitability Statements (VEX)

This file records dependency advisories that are knowingly not fixed in rsNomad,
with the rationale for non-exploitability. The machine-readable ignore for
`cargo audit` lives in `.cargo/audit.toml`; keep the two in sync.

## RUSTSEC-2026-0620 — curve25519-dalek AVX-512 scalar multiplication bug

- **Dependency:** `curve25519-dalek` 4.1.3 (transitive, via rsReticulum)
- **Status:** not affected / not exploitable
- **Affected component:** AVX-512 backend of curve25519-dalek, enabled only on
  nightly toolchains with `avx512ifma`/`avx512vl` target features.
- **Why rsNomad is not affected:** CI and release builds use stable Rust, which does
  not enable the AVX-512 backend. Reticulum Links use x25519, which is explicitly
  unaffected by this advisory.
- **Action:** remove the ignore from `.cargo/audit.toml` and `deny.toml` once
  rsReticulum moves to `curve25519-dalek >= 5.1.0`.

## Process

Any new advisory that blocks CI must be either fixed by updating the dependency or
documented here and in `.cargo/audit.toml` / `deny.toml` with a clear
exploitability analysis. Justifications that cannot show non-exploitability are not
accepted.

## Summary

<!-- What does this change and why? Link related issues. -->

## Tests

- [ ] Added or updated automated tests for new/changed behavior
- [ ] `cargo test --workspace --locked` passes locally
- [ ] `cargo clippy --workspace --all-targets --locked -- -D warnings` passes
- [ ] `cargo fmt -p nomad-core -- --check` passes

## Docs and compatibility

- [ ] Updated `README.md` / docs for interface or behavior changes
- [ ] Updated `CHANGELOG.md` if user-visible
- [ ] Checked NomadNet 1.5.2 / Reticulum compatibility impact and documented intentional differences

## Security

<!-- Note impacts on path resolution, ACLs, CGI, media conversion, request decoding, or trust boundaries. Write "none" if not applicable. -->

## Checklist

- [ ] Commits are signed off with `git commit -s` (DCO) — see `CONTRIBUTING.md`
- [ ] No credentials, private keys, or generated binaries are included
- [ ] Change is focused and ready for review

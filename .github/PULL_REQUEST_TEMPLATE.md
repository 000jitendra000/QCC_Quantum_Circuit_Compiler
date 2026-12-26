## Summary

Closes #

<!-- Briefly describe what changed and why. -->

## Type of Change

- [ ] Bug fix
- [ ] Feature
- [ ] Performance improvement
- [ ] Documentation / tooling
- [ ] Refactor (no behavior change)

## Verification Checklist

- [ ] `cargo fmt --check` (and touched sub-crate manifests) passes
- [ ] `cargo clippy --all-targets -- -D warnings` passes
- [ ] Targeted `cargo test` / `pytest` / `test_playground_assets.py` checks pass
- [ ] Zero `unsafe` introduced outside `crates/qcc-capi/src/` (and root `qcc` remains pure Rust / one-way isolated)
- [ ] Deterministic output and unitary equivalence (`<= 1e-9` up to global phase, clean ancillas) preserved where applicable
- [ ] Relevant tests and documentation/rustdoc comments added or updated

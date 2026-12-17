# Dependency policy

How Patchwork chooses, centralizes, and audits third-party Rust crates.

## Principles

1. **Prefer existing workspace dependencies.** Check `[workspace.dependencies]` in `Cargo.toml` and `Cargo.lock` before adding a crate. Reuse what is already in the dependency graph when it fits.
2. **Adopt maintained crates for infrastructure.** Use well-tested crates for parsing, diffing, cryptography, Unicode, terminal emulation, and structured formats instead of hand-rolling parsers or algorithms.
3. **Centralize versions in root `Cargo.toml`.** Declare every third-party crate in `[workspace.dependencies]` with `default-features = false` where supported, and turn on only the required features in member `Cargo.toml` files using `{ workspace = true, features = [...] }`.
4. **Keep `patchwork-runtime` and Android lean.** Do not pull desktop-only or heavyweight crates into `crates/patchwork-domain`, `crates/patchwork-protocol`, or `crates/patchwork-runtime`.

## Compliance and auditing

- **Licenses and advisories:** Every dependency must satisfy `deny.toml` (allowed licenses, crates.io registry only, and advisory checks).
- **Unused dependencies:** Check library crates for unused direct dependencies with:

```bash
cargo clippy --workspace --lib -- -W unused-crate-dependencies
```

- **Duplicate versions:** Inspect version duplication with:

```bash
cargo tree --duplicates
```

- **Build timings:** Check whether a new dependency hurts incremental or clean compile times with:

```bash
cargo build --workspace --timings
```

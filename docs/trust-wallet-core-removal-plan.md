# Trust Wallet Core Removal Plan

Date: 2026-04-06

## Current Status

Completed. The active Vaulted product path is Pure Rust and the vendored Trust Wallet Core tree has been removed.

- `vaulted-core` builds and signs in Rust
- `src-tauri` consumes `vaulted-core`
- there is no active `twc` feature
- there is no `TWC_LIB_DIR` integration path
- there are no active code references to `vaulted-core/vendor/trust-wallet-core`

This means Trust Wallet Core is no longer part of the repository's active code or vendor surface.

## Verification Summary

The repository was checked for active references outside vendor paths.

Relevant outcomes:

- no active source reference to `trust-wallet-core`
- no active source reference to `TrustWalletCore`
- no active source reference to `TWC_LIB_DIR`
- no active source reference to `twc`
- `vaulted-core/Cargo.toml` is Pure Rust only
- `vaulted-core/src/crypto/mod.rs` implements the current supported chain logic directly in Rust

## Recommended Migration

### Phase 1: Keep Current Stable State

Already done:

- product path runs without Trust Wallet Core
- duplicate root vendor tree was removed
- third-party policy and audit docs were added

### Phase 2: Pre-Removal Safety Check

Before deleting `vaulted-core/vendor/trust-wallet-core`, re-run:

1. `cargo check` in `vaulted-core`
2. `cargo check` in `src-tauri`
3. `npm run build` in `frontend`
4. `powershell -ExecutionPolicy Bypass -File scripts/check-third-party.ps1`
5. a repo search for:
   - `trust-wallet-core`
   - `TrustWalletCore`
   - `TWC_LIB_DIR`
   - `twc`

If these remain clean, removal is low-risk.

### Phase 3: Remove The Remaining Vendor Tree

Completed:

- `vaulted-core/vendor/trust-wallet-core` removed

Updated:

- `AGENTS.md`
- `THIRD_PARTY_POLICY.md`
- `THIRD_PARTY_AUDIT.md`
- `scripts/check-third-party.ps1`

So that the repository no longer assumes any vendored Trust Wallet Core tree exists.

### Phase 4: Post-Removal Validation

Run again:

1. `cargo check` in `vaulted-core`
2. `cargo test` in `vaulted-core`
3. `cargo check` in `src-tauri`
4. `cargo test` in `src-tauri`
5. `npm run build` in `frontend`

### Phase 5: Documentation Cleanup

After full removal:

- remove any remaining mention of vendored Trust Wallet Core from contributor docs
- keep the Pure-Rust architecture as the only supported backend model

## Risks

Removal risk was low because the tree was not part of the active build path.

The main residual risk is non-code process risk:

- someone may later assume the vendored tree is still authoritative
- stale docs may continue referencing it

## Target End State

Vaulted now ends up with:

- no Trust Wallet Core dependency
- no native wallet-core FFI path
- no vendored wallet-core source tree
- one fully owned Pure-Rust wallet core
- smaller audit surface and simpler cross-platform maintenance

# Vaulted Security Philosophy

Vaulted is a self-custody wallet. Users keep full control over their seed, keys, and funds at all times.

## Core Principles

### 1. No Maintainer-Hosted Dependency

Vaulted must not depend on infrastructure operated by the maintainer in order for users to access their wallet or funds.

Allowed network dependencies are limited to non-custodial functions such as:

- public chain access for balance, history, and transaction broadcast
- price feeds
- chart data
- swap integrations

Secrets, signing, and wallet ownership must never depend on the maintainer's PC, server, or private backend.

### 2. Self Custody First

- seed phrases and private keys stay on the user's device
- transaction signing happens locally
- no secret exfiltration
- no hidden custody path

### 3. Offline-First For Secrets

Vaulted should be designed as offline-first for secret material:

- key generation is local
- derivation is local
- encryption is local
- signing is local

Networking is acceptable only where blockchain interaction or market/swap data requires it, and only in ways that do not transfer custody.

### 4. Security Above Convenience

Vaulted should prefer:

- proven cryptographic primitives
- minimal secret lifetimes in memory
- fail-closed behavior on corruption or invalid state
- small and auditable dependency surfaces
- reproducible, source-based build paths where possible

Vaulted should reject convenience features that weaken custody or increase hidden trust assumptions.

### 5. Open Source Trust Model

Wallet-critical code should be open source and reviewable so users can verify:

- how secrets are stored
- how keys are derived
- how signing works
- what network paths exist
- what data the app can emit

The trust model is code transparency, not branding.

## Engineering Rules Derived From This Philosophy

- No maintainer-hosted wallet backend.
- No secret logging.
- No analytics or telemetry in wallet-critical paths.
- No hidden remote control or recovery mechanisms.
- No dependency on prebuilt opaque wallet-core binaries in the supported product path.
- Keep the active wallet backend Pure Rust unless a reviewed architecture change is approved.

## Practical Interpretation

Vaulted is not literally network-free. A wallet still needs chain access for balances, history, and broadcast.

The intended meaning is:

- offline for secrets and signing
- no maintainer-hosted backend dependency
- network only for non-custodial chain access and market/swap features

## Bar For Release

Vaulted should aim to be top-of-the-line security-wise by applying best practices wherever feasible:

- local signing only
- aggressive secret zeroization
- minimal attack surface
- strict input validation
- deterministic tests for signing paths
- failure-case tests
- backup/restore roundtrip tests
- independent security review for wallet-critical logic

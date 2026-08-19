# Third-Party Policy

This repository follows a strict third-party policy for wallet and cryptography dependencies.

## Goals

- Keep secret material local to Vaulted-controlled code paths.
- Avoid maintainer-hosted backend dependencies.
- Prefer source-built and reproducible dependency paths.
- Keep the audit surface as small and explicit as possible.

## Rules

1. No vendored Trust Wallet Core tree is allowed in the active repository state.

2. Release and development workflows must not depend on prebuilt upstream wallet binaries.

3. Build and packaging paths that fetch remote binaries or packages may exist in vendored upstream code, but they must not be part of Vaulted's release path.

4. Dev-only tools with external network access must stay out of normal build and release flows.

5. Secret-exporting APIs from third-party libraries must not be used by Vaulted application code unless there is a documented, reviewed reason.

## Current Deny List

These patterns are not allowed in Vaulted-owned release paths:

- Swift `binaryTarget(...)`-based upstream binary fetches
- GitHub Package authentication requirements for core wallet functionality
- helper scripts that `curl` or `wget` build dependencies during the release build
- explorer-ping or similar networked maintenance tools in release automation
- third-party APIs that return mnemonic or seed material into non-core application layers

## Current Allow List

These are acceptable only when isolated to intentionally reviewed third-party code and not used by Vaulted release flows:

- upstream sample apps
- upstream CI definitions
- upstream packaging files for platforms Vaulted is not using
- upstream test harnesses
- upstream maintenance scripts

## Review Expectations

Any future third-party update should answer:

- Does it introduce a new network dependency?
- Does it introduce a prebuilt binary path?
- Does it widen secret exposure APIs?
- Does it duplicate existing vendored code?
- Is it required by an active Vaulted feature path?

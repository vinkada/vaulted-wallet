# Third-Party Audit

Date: 2026-04-06

Scope reviewed:

- historical Trust Wallet Core vendor trees previously present in the repo

## Summary

No clear evidence of hidden phishing behavior, stealth telemetry, clipboard harvesting, or obvious secret exfiltration was found in the reviewed third-party wallet core sources.

The meaningful risks were integration and supply-chain related rather than obviously malicious:

- prebuilt binary download paths in upstream packaging files
- build helper scripts that download dependencies from the internet
- maintenance scripts with explicit network calls
- broad upstream APIs that can expose mnemonic or seed material if misused

## Important Notes

1. This was a strict code review pass, not a formal cryptographic audit.
2. Findings were assessed against Vaulted's product philosophy:
   - self-custody
   - no maintainer-hosted backend dependency
   - no unnecessary secret export from core
   - reproducible build preference

## Findings

### Medium

Upstream Swift packaging includes binary download targets instead of requiring local source builds.

Examples from the removed vendor tree:

- `Package.swift`

### Medium

Upstream build tooling downloads dependencies with `curl` and `wget`.

Examples from the removed vendor tree:

- `tools/download-dependencies`
- `Dockerfile`

### Low

Upstream maintenance tooling includes explicit network requests, such as explorer pinging.

Examples from the removed vendor tree:

- `tools/registry`

### Low

The upstream wallet API surface includes methods that can return mnemonic or seed material if directly used.

Examples from the removed vendor tree:

- `src/interface/TWHDWallet.cpp`

## Remediation Applied In This Repo

- Removed the redundant root-level `vendor/trust-wallet-core` copy.
- Removed the remaining `vaulted-core/vendor/trust-wallet-core` copy.
- Documented repository-level third-party policy.
- Added a local check script to catch policy regressions.

## Recommended Ongoing Practice

- Do not route Vaulted release workflows through upstream packaging or sample app paths.
- Do not use third-party secret-exporting APIs in application code.
- Re-run the local third-party check when vendor content or release paths change.

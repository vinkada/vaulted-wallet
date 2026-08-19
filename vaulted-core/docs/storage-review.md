# Storage And Encryption Review

Date: 2026-04-06

## Findings

1. High: metadata corruption currently resets the manifest to default and drops the active-wallet pointer.
This is fail-closed for secret access because `vaulted_get_addresses` returns `WalletNotFound` until the wallet is restored again, but it is still a recoverability issue. The vault seed file remains intact, so a guided manifest rebuild flow should exist before first production use.

2. Medium: the storage root is intentionally fixed to `C:\Vaulted` for normal Windows use.
That keeps wallet data, encrypted backups, manifest state and related app files out of `%APPDATA%`/Roaming. `VAULTED_DATA_DIR` remains available as an explicit override for tests and controlled environments.

3. Medium: DPAPI protects both manifest/settings/history payloads and the AES-GCM envelope.
That means data is machine/user-context bound, which is useful locally, but backup portability depends on the encrypted seed file plus the user password and a restore path that rebuilds metadata on the new install.

4. Medium: `WalletNotFound` after manifest corruption is correct from a secrecy standpoint, but user experience will look like “wallet vanished”.
The current code is conservative. A production UX should distinguish between “no wallet exists” and “metadata corrupted; restore required”.

5. Low: `StorageError::MissingAppData` exists but is not currently surfaced because the runtime path no longer depends on `%APPDATA%`.
This is not a security defect, but it means the error enum is slightly out of sync with runtime behavior.

## What looks sound

- Seed material is encrypted with Argon2id-derived AES-256-GCM keys.
- The AES envelope is additionally wrapped with DPAPI.
- Sensitive byte buffers use `Zeroizing`.
- Truncated envelope parsing is fail-closed.
- Wrong-password behavior fails on decrypt rather than returning partial plaintext.

## Recommended next actions

1. Add a dedicated “rebuild manifest from vault files” recovery path.
2. Keep `C:\Vaulted` as the default storage root unless there is a deliberate migration plan.
3. Add explicit versioning to the vault file format before first production release.
4. Add a user-visible corruption state for manifest/settings/history recovery.

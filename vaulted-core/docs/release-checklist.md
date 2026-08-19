# Release Checklist

## Build and static checks

1. Run `cargo check`.
2. Run `cargo test`.
3. Run `cargo clippy --all-targets -- -D warnings`.
## Wallet safety checks

1. Verify create, restore, and address derivation for BTC, ETH, SOL, LTC.
2. Verify deterministic signing tests for BTC, LTC, ETH, SOL, USDT, USDC.
3. Verify wrong-password behavior fails closed.
4. Verify malformed vault files do not decrypt.
5. Verify corrupted manifest/settings/history files do not expose secrets.
6. Verify backup and restore roundtrip in a fresh data directory.

## Live smoke checks

1. Run testnet smoke transactions for every send path.
2. Record tx hashes and receiving addresses.
3. Confirm finality on-chain.
4. Run mainnet smoke transactions only after testnet passes and with minimal approved amounts.

## Operational checks

1. Confirm release artifacts do not include `target/`, local library paths, secrets, or funded mnemonics.
2. Confirm storage root behavior is understood for the target environment.
3. Confirm provider endpoints and API keys are configured explicitly for the release environment.
4. Confirm rollback plan and restore instructions are written and reviewed.

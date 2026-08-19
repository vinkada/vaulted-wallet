# Live Smoke Tests

Date: 2026-04-06

## Status

Live testnet/mainnet smoke tests were not executed in this environment.

Blockers:

- no funded smoke-test wallets were provided
- no RPC or broadcast credentials were provided
- this crate currently signs and serializes transactions but does not contain a built-in network client

## Required preconditions

1. Provide funded smoke-test wallets for BTC, LTC, ETH, SOL.
2. Provide funded token balances for USDT and USDC on the selected EVM network.
3. Define the exact network per asset.
BTC/LTC: testnet or mainnet UTXOs and a broadcast endpoint.
ETH/USDT/USDC: chain id, nonce source, gas source, and a raw-transaction broadcast endpoint.
SOL: recent blockhash source and a send-transaction endpoint.
4. Define destination addresses controlled by the team for reconciliation.

## Smoke sequence

1. Restore the wallet in a fresh data directory.
2. Derive and verify sender addresses.
3. Build and sign one minimum-value outbound transaction per send path.
4. Broadcast each signed payload through the network-specific endpoint.
5. Verify the transaction hash appears on-chain and that the receiving address balance changes.
6. Re-open the app data directory and confirm history/manifest state remains consistent.
7. Repeat the restore flow in a second fresh directory and confirm address continuity.

## Minimal harness design

- Keep live tests opt-in and excluded from default `cargo test`.
- Read all secrets and RPC endpoints from environment variables.
- Print signed payload, tx hash, and network for operator audit logs.
- Never hard-code funded mnemonics, private keys, or API keys.
- Run testnet first; run mainnet only with pre-approved tiny-value transfers.

## Suggested environment variables

- `VAULTED_SMOKE_MNEMONIC`
- `VAULTED_SMOKE_PASSWORD`
- `VAULTED_BTC_BROADCAST_URL`
- `VAULTED_LTC_BROADCAST_URL`
- `VAULTED_ETH_RPC_URL`
- `VAULTED_SOL_RPC_URL`
- `VAULTED_USDT_CONTRACT`
- `VAULTED_USDC_CONTRACT`

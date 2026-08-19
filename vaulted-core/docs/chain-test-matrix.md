# Chain Test Matrix

Date: 2026-04-06

## Deterministic coverage

| Surface | API | Coverage | Notes |
| --- | --- | --- | --- |
| BTC single-input signing | `vaulted_sign_bitcoin` | exact raw tx assertion | `src/lib.rs` |
| BTC multi-input send path | `vaulted_build_and_sign_btc_tx` | exact raw tx assertion | `src/lib.rs` |
| BTC low-level serialization | `sign_bitcoin_psbt`, `build_and_sign_btc_tx` | exact raw tx assertions | `src/crypto/mod.rs` |
| ETH native EIP-1559 | `vaulted_sign_ethereum` | exact raw tx assertion | `src/lib.rs` |
| ETH low-level EIP-1559 | `sign_ethereum_eip1559` | exact raw tx assertion | `src/crypto/mod.rs` |
| USDT ERC-20 | `vaulted_sign_erc20_transfer` | exact raw tx assertion | `src/lib.rs` |
| USDC ERC-20 | `vaulted_sign_erc20_transfer` | exact raw tx assertion | `src/lib.rs` |
| ERC-20 calldata encoding | `erc20_mainnet_transfer_request` | selector and ABI argument assertion | `src/crypto/mod.rs` |
| SOL transfer | `vaulted_sign_solana_transfer` | exact base58 signed tx assertion | `src/lib.rs` |
| SOL low-level message/signing | `sign_solana_transfer` | exact base58 signed tx assertion | `src/crypto/mod.rs` |
| LTC transfer | `vaulted_build_and_sign_ltc_tx` | exact raw tx assertion | `src/lib.rs` |
| LTC low-level serialization | `build_and_sign_ltc_tx` | exact raw tx assertion | `src/crypto/mod.rs` |

## Failure-path coverage

| Scenario | Coverage |
| --- | --- |
| wrong password / wrong PIN equivalent | decrypt failure asserted in `src/storage/mod.rs` and bubbled through `src/lib.rs` |
| malformed vault file | invalid format asserted in `src/storage/mod.rs` |
| corrupted manifest | safe reset in storage; fail-closed and recovery path asserted in `src/lib.rs` |
| corrupted settings | default reset asserted in `src/storage/mod.rs` |
| corrupted tx history | default reset asserted in `src/storage/mod.rs` |
| invalid SOL blockhash | error asserted in `src/crypto/mod.rs` |
| insufficient funds for BTC | error asserted in `src/crypto/mod.rs` |

## Remaining gaps

- No live RPC-backed broadcast tests exist in this crate yet.
- No malformed remote API response tests exist because this crate currently has no network client layer.
- Pure-Rust signing is the only supported backend; there is no alternate Trust Wallet Core verification path anymore.

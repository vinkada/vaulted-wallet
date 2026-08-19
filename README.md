# Vaulted Wallet

Vaulted is a desktop self-custody crypto wallet built with Tauri 2, a Vite/Tailwind frontend, and a Rust wallet core. It is designed around local key generation, local signing, encrypted local storage, and no maintainer-hosted wallet backend.

The application runs as a small tray-style desktop wallet. The frontend lives in `frontend/`, the Tauri shell and command bridge live in `src-tauri/`, and wallet-critical cryptography and storage code live in `vaulted-core/`.

## Features

- Create and restore local wallets from BIP-39 seed phrases.
- Optional BIP-39 passphrase support.
- BTC, ETH, SOL, and LTC address derivation and signing paths.
- ERC-20 and SPL token support for configured tokens such as USDT and USDC.
- Send, receive, balance, transaction history, address book, and QR flows.
- Watch-only wallet import from xpub.
- Encrypted local backups and SLIP-39 Shamir recovery share export/restore.
- Custom RPC endpoint settings and optional SOCKS5/SOCKS5H proxy support.
- Price, chart, and swap integrations for non-custodial wallet workflows.
- Tray window behavior with session locking, idle timeout, screenshot protection, and clipboard auto-clear behavior.

## Security Model

Vaulted is built as a self-custody wallet:

- Seed phrases, private keys, and signing operations stay local.
- Wallet storage is encrypted locally.
- Network access is used for chain data, broadcast, prices, charts, and swap provider calls.
- The app must not require a maintainer-operated backend for wallet access or signing.
- The active wallet backend is pure Rust; prebuilt opaque wallet-core binaries are intentionally excluded from the supported product path.

Read the security and third-party policy documents before changing wallet-critical code:

- [SECURITY_PHILOSOPHY.md](SECURITY_PHILOSOPHY.md)
- [THIRD_PARTY_POLICY.md](THIRD_PARTY_POLICY.md)
- [THIRD_PARTY_AUDIT.md](THIRD_PARTY_AUDIT.md)
- [vaulted-core/docs/release-checklist.md](vaulted-core/docs/release-checklist.md)
- [vaulted-core/docs/chain-test-matrix.md](vaulted-core/docs/chain-test-matrix.md)

Do not treat a local build as production-ready without running the release checklist, live smoke checks, and an independent review of wallet-critical changes.

## Requirements

- Windows development environment. The current Tauri bundle target is NSIS for Windows.
- Node.js and npm.
- Rust toolchain with Cargo. `src-tauri/Cargo.toml` declares Rust `1.77.2`.
- Tauri CLI v2 available as `cargo tauri`.
- Microsoft Edge WebView2 runtime for running the Tauri app on Windows.

Install the Tauri CLI if `cargo tauri --version` is not available:

```powershell
cargo install tauri-cli --version "^2" --locked
```

## Install Dependencies

From the repository root:

```powershell
npm install --prefix frontend
```

Rust dependencies are resolved by Cargo automatically when running the Tauri app, tests, or builds.

## Run In Development

Start the full desktop app through Tauri:

```powershell
cd frontend
npm run tauri:dev
```

This uses the Tauri config in `src-tauri/tauri.conf.json`, starts the Vite dev server on `http://localhost:1420`, and launches the desktop shell.

For frontend-only development:

```powershell
cd frontend
npm run dev
```

The browser-only frontend is useful for layout work, but wallet commands that call Tauri/Rust APIs require the full Tauri app.

## Build

Build the frontend only:

```powershell
cd frontend
npm run build
```

Build the desktop app and Windows installer:

```powershell
cd frontend
npm run tauri:build
```

The Tauri build uses:

- frontend build output: `frontend/dist`
- Tauri config: `src-tauri/tauri.conf.json`
- Windows bundle target: NSIS
- expected installer output: `src-tauri/target/release/bundle/nsis/`

## Test And Checks

Run the Rust wallet-core test suite:

```powershell
cargo test --manifest-path vaulted-core/Cargo.toml
```

Run the Tauri-side Rust tests:

```powershell
cargo test --manifest-path src-tauri/Cargo.toml
```

Run the third-party policy guard:

```powershell
powershell -ExecutionPolicy Bypass -File scripts/check-third-party.ps1
```

Useful release checks are also documented in:

```text
vaulted-core/docs/release-checklist.md
vaulted-core/docs/live-smoke-tests.md
```

## Repository Layout

```text
frontend/                 Vite/Tailwind UI and Tauri API calls
frontend/src/app.js       Main frontend state/render/event orchestration
frontend/src/components/  UI modules for auth, wallet, send, receive, swap, settings
src-tauri/                Tauri 2 desktop shell, commands, tray behavior, network bridge
src-tauri/src/commands/   Rust command handlers exposed to the frontend
src-tauri/src/net/        RPC endpoint and proxy selection helpers
vaulted-core/             Wallet-critical Rust library
vaulted-core/src/crypto/  Mnemonic, derivation, transaction signing, validation
vaulted-core/src/storage/ Encrypted wallet storage, settings, history, address book
scripts/                  Repository policy and maintenance checks
docs/                     Project planning and audit notes
```

## Runtime Data

By default, wallet data is stored under:

```text
C:\Vaulted
```

For development and tests, use `VAULTED_DATA_DIR` to isolate local data:

```powershell
$env:VAULTED_DATA_DIR = "$PWD\.local-vaulted-data"
cd frontend
npm run tauri:dev
```

Never reuse a funded production wallet data directory for development experiments.

## External Services

The app can connect to public providers for non-custodial functions:

- chain and broadcast APIs such as mempool.space, Etherscan, Solana RPC, BlockCypher, and Cloudflare Ethereum RPC
- CoinGecko and Kraken for market data
- SideShift for swap quote/order/status flows

Custom RPC endpoints and a SOCKS5/SOCKS5H proxy can be configured in app settings. Signing and secret handling are still local.

## Common Commands

```powershell
# install frontend dependencies
npm install --prefix frontend

# run the desktop wallet in dev mode
cd frontend
npm run tauri:dev

# build the desktop wallet
cd frontend
npm run tauri:build

# run wallet-core tests
cargo test --manifest-path vaulted-core/Cargo.toml

# run Tauri-side tests
cargo test --manifest-path src-tauri/Cargo.toml

# check third-party policy
powershell -ExecutionPolicy Bypass -File scripts/check-third-party.ps1
```

## License

`src-tauri/Cargo.toml` currently declares the app license as proprietary.

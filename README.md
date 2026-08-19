# Vaulted Wallet

Desktop self-custody crypto wallet for Windows. Keys are generated, stored, and signed locally.

Supports BTC, ETH, SOL, and LTC, plus send, receive, swaps, and a tray app.

## Run

```powershell
npm install --prefix frontend
cd frontend
npm run tauri:dev
```

## Build

```powershell
cd frontend
npm run tauri:build
```

## Layout

- `frontend/` — UI
- `src-tauri/` — desktop shell
- `vaulted-core/` — wallet cryptography and storage

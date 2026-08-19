export function renderWalletList({
  escapeHtml,
  privateInputAttributes,
  state,
}) {
  if (!state.userMenuOpen) {
    return "";
  }

  const walletRows = (state.wallets.length ? state.wallets : [{ name: "Main Wallet", vaultFile: "wallet_main.enc", btcAddress: "", ethAddress: "", solAddress: "", ltcAddress: "", xmrAddress: "" }])
    .map((wallet) => `
      <button class="flex w-full items-center justify-between px-4 py-3 text-left text-sm text-on-surface active:bg-surface-container-highest" data-wallet-select="${escapeHtml(wallet.name)}">
        <span class="min-w-0">
          <span class="block truncate">${escapeHtml(wallet.name)}</span>
          ${wallet.passphraseProtected ? '<span class="mt-1 inline-flex rounded-full bg-primary/15 px-2 py-0.5 text-[9px] font-semibold uppercase tracking-wide text-primary">Passphrase-protected</span>' : ""}
          ${wallet.watchOnly ? '<span class="mt-1 inline-flex items-center gap-1 rounded-full bg-surface-container-highest px-2 py-0.5 text-[9px] font-semibold uppercase tracking-wide text-on-surface-variant"><span class="material-symbols-outlined text-[12px]">visibility</span>Watch-only</span>' : ""}
        </span>
        ${wallet.name === state.activeWalletId ? '<span class="material-symbols-outlined text-base text-primary">check</span>' : ""}
      </button>
    `)
    .join("");
  return `
    <div class="fixed inset-0 z-[65]" data-action="close-user-menu"></div>
    <div class="absolute left-0 top-[50px] z-[66] w-[260px] overflow-hidden rounded-xl border border-[#333333] bg-[#1a1919]/95 backdrop-blur-xl">
      ${walletRows}
      <div class="h-px bg-[#333333]"></div>
      ${state.addWalletMode ? `
        <div class="px-4 py-3">
          <input id="new-wallet-name-input" class="w-full rounded-lg bg-surface-container px-3 py-2 text-sm text-on-surface outline-none" placeholder="Wallet Name" value="${escapeHtml(state.addWalletName)}" ${privateInputAttributes} />
          <div class="mt-2 text-[11px] text-on-surface-variant">This creates a new wallet with a new seed phrase.</div>
          <div class="mt-3 grid grid-cols-2 gap-2">
            <button class="rounded-full bg-surface-container-highest py-2 text-xs font-semibold text-on-surface" data-action="cancel-add-wallet">Cancel</button>
            <button id="create-wallet-btn" class="rounded-full py-2 text-xs font-semibold ${state.addWalletName.trim() ? "kinetic-gradient text-on-primary" : "bg-[#333333] text-on-surface opacity-50 cursor-not-allowed"}" data-action="create-sub-wallet" ${state.addWalletName.trim() ? "" : "disabled"}>Create</button>
          </div>
        </div>
      ` : `
        <button class="flex w-full items-center px-4 py-3 text-left text-sm text-on-surface active:bg-surface-container-highest" data-action="lock-wallet">
          <span class="material-symbols-outlined mr-2 text-[16px] text-primary">lock</span>
          <span>Lock wallet</span>
        </button>
        <button class="flex w-full items-center px-4 py-3 text-left text-sm text-on-surface active:bg-surface-container-highest" data-action="lock-logout">
          <span class="material-symbols-outlined mr-2 text-[16px] text-primary">logout</span>
          <span>Logout</span>
        </button>
      `}
    </div>
  `;
}

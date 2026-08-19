export function renderSendReview(deps) {
  const { escapeHtml, formatUsd, getNetworkLabel, getPendingSendFeeParts, getSelectedSendMeta, getSendUsdValue, maskedValue, renderAssetLogo, renderBackButton, state } = deps;
  const meta = getSelectedSendMeta();
  const usdValue = formatUsd(getSendUsdValue());
  const fee = getPendingSendFeeParts(meta.symbol);
  const networkLabel = getNetworkLabel(meta.symbol);
  const actionLabel = state.loading && meta.symbol === "BTC" ? (state.loadingMessage || "Broadcasting...") : "Slide to Send";
  const recipientLabel = state.resolvedRecipient
    ? `${state.resolvedRecipient.name} (${state.resolvedRecipient.address})`
    : state.sendForm.recipient;

  return `
    <main class="relative mx-auto flex h-screen w-full max-w-[380px] flex-col px-4 pb-6 pt-6">
      ${renderBackButton()}
      <section class="flex min-h-0 flex-1 flex-col pt-8">
        <div class="text-center">
          <div class="inline-flex h-14 w-14 items-center justify-center rounded-full bg-surface-container-low">
            ${renderAssetLogo(meta.key, 34)}
          </div>
          <div class="mt-3 text-xs text-on-surface-variant">Sending</div>
          <div class="mt-2 font-headline text-3xl font-medium text-primary">${escapeHtml(state.sendForm.amount)} ${escapeHtml(meta.symbol)}</div>
          <div class="mt-1 text-sm text-on-surface-variant">${maskedValue(usdValue)}</div>
        </div>
        <div class="mt-6 h-px bg-[#333333]"></div>
        <div class="mt-6 space-y-3 rounded-[1.25rem] bg-surface-container-low p-4 text-sm">
          <div class="flex items-start justify-between gap-3">
            <span class="text-on-surface-variant">Network Fee</span>
            <span class="text-right text-on-surface">
              <span class="block">${escapeHtml(fee.label)}</span>
              ${fee.fiatLabel ? `<span class="mt-1 block text-xs text-on-surface-variant">${escapeHtml(fee.fiatLabel)}</span>` : ""}
            </span>
          </div>
          <div class="flex items-start justify-between gap-3">
            <span class="text-on-surface-variant">Network</span>
            <span class="max-w-[190px] text-right text-on-surface">${escapeHtml(networkLabel)}</span>
          </div>
          <div class="flex items-start justify-between gap-3">
            <span class="text-on-surface-variant">To</span>
            <span class="max-w-[190px] break-all text-right font-mono text-[12px] leading-5 text-on-surface">${escapeHtml(recipientLabel)}</span>
          </div>
        </div>
        <div class="mt-4 rounded-[1.1rem] border border-error/20 bg-error/10 px-4 py-3 text-sm text-error">
          ${escapeHtml(meta.symbol)} transactions can't be reversed
        </div>
        <button class="mt-auto flex w-full items-center justify-center gap-2 rounded-full kinetic-gradient py-3 font-headline text-base font-medium text-on-primary ${state.loading ? "opacity-60 cursor-not-allowed" : "active:scale-95"}" data-action="slide-send" ${state.loading ? "disabled" : ""}>
          <span class="material-symbols-outlined text-[18px]">east</span>
          <span>${actionLabel}</span>
        </button>
      </section>
    </main>
  `;
}

export function renderSendSuccess(deps) {
  const { escapeHtml, formatCompactAddress, getSelectedSendMeta, getTransactionExplorerUrl, getTransactionsForSymbol } = deps;
  const lastTx = getTransactionsForSymbol(getSelectedSendMeta().symbol)[0];
  const explorerUrl = lastTx ? getTransactionExplorerUrl(lastTx) : "";
  return `
    <main class="mx-auto flex h-screen w-full max-w-[380px] flex-col items-center justify-center px-6 pb-[64px] pt-6 text-center">
      <div class="flex h-16 w-16 items-center justify-center rounded-full bg-emerald-500/15 text-emerald-300">
        <span class="material-symbols-outlined text-[34px]">check</span>
      </div>
      <h2 class="mt-5 font-headline text-2xl font-medium text-on-surface">Transaction Sent!</h2>
      ${lastTx ? `<div class="mt-3 text-xs text-on-surface-variant">TX ID: ${escapeHtml(formatCompactAddress(lastTx.txId))}</div>` : ""}
      ${lastTx ? `<button class="mt-3 text-xs text-primary" data-action="open-transaction-link" data-tx-url="${escapeHtml(explorerUrl)}">View on explorer</button>` : ""}
    </main>
  `;
}

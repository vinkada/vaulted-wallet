export function renderSendSelect(deps) {
  const { escapeHtml, formatAssetBalance, formatUsd, getAssetBalance, getEnabledTokens, isTransferSupported, maskedValue, renderAssetLogo, renderBackButton, state } = deps;
  const enabledTokens = getEnabledTokens().filter((token) => isTransferSupported(token.symbol));
  const sortedTokens = [...enabledTokens].sort((left, right) => {
    const leftValue = getAssetBalance(left.symbol) * Number(state.marketData[left.symbol.toLowerCase()]?.price ?? 0);
    const rightValue = getAssetBalance(right.symbol) * Number(state.marketData[right.symbol.toLowerCase()]?.price ?? 0);
    return rightValue - leftValue;
  });

  return `
    <main class="relative mx-auto flex h-screen w-full max-w-[380px] flex-col px-4 pb-6 pt-6">
      ${renderBackButton()}
      <section class="shrink-0 pt-8">
        <h2 class="font-headline text-2xl font-medium tracking-tight text-on-surface">Select Asset</h2>
      </section>
      <section class="assets-list-container mt-5 min-h-0 flex-1 overflow-y-auto [scrollbar-width:none] [-ms-overflow-style:none]">
        <div class="space-y-2 pb-2">
          ${sortedTokens.map((token) => {
            const balance = formatAssetBalance(token.symbol);
            const usdValue = formatUsd(getAssetBalance(token.symbol) * Number(state.marketData[token.symbol.toLowerCase()]?.price ?? 0));
            const symbol = escapeHtml(token.symbol);
            const symbolKey = escapeHtml(token.symbol.toLowerCase());
            return `
              <button class="flex w-full items-center justify-between rounded-[1rem] bg-surface-container-low px-3 py-3 text-left active:scale-[0.99]" data-send-asset="${symbolKey}">
                <div class="flex min-w-0 items-center gap-3">
                  ${renderAssetLogo(token.symbol.toLowerCase(), 30)}
                  <div>
                    <div class="text-sm font-semibold text-on-surface">${escapeHtml(token.name)}</div>
                    <div class="text-[11px] text-on-surface-variant">${maskedValue(balance)}</div>
                  </div>
                </div>
                <div class="text-right">
                  <div class="text-sm font-semibold text-on-surface">${maskedValue(usdValue)}</div>
                  <div class="text-[11px] text-on-surface-variant">${symbol}</div>
                </div>
              </button>
            `;
          }).join("")}
        </div>
      </section>
    </main>
  `;
}

export function renderSendForm(deps) {
  const { escapeHtml, formatUsd, getSelectedSendMeta, getSendUsdValue, isSendScreenValid, maskedValue, privateInputAttributes, renderAssetLogo, renderBackButton, renderFeeTierSelector, renderSendReserveHint, state } = deps;
  const meta = getSelectedSendMeta();
  const amount = Number(state.sendForm.amount || 0);
  const usdValue = getSendUsdValue();
  const canReview = isSendScreenValid();
  const selectedTotal = state.selectedUtxos.reduce((sum, utxo) => sum + Number(utxo.value || 0), 0) / 100_000_000;

  return `
    <main class="relative mx-auto flex h-screen w-full max-w-[380px] flex-col px-4 pb-6 pt-6">
      ${renderBackButton()}
      <section class="shrink-0 pt-8">
        <div class="flex items-center gap-3">
          ${renderAssetLogo(meta.key, 30)}
          <h2 class="font-headline text-2xl font-medium tracking-tight text-on-surface">Send ${escapeHtml(meta.title)}</h2>
        </div>
      </section>
      <section class="mt-6 flex min-h-0 flex-1 flex-col">
        <div class="rounded-[1.25rem] bg-surface-container-low p-4">
          <div class="flex items-center gap-3">
            <input id="send-amount-screen-input" class="min-w-0 flex-1 bg-transparent font-headline text-4xl font-medium tracking-tight text-on-surface outline-none placeholder:text-on-surface-variant/40" type="number" min="0" step="any" inputmode="decimal" placeholder="0.00" value="${escapeHtml(state.sendForm.amount)}" data-send-amount-screen ${privateInputAttributes} />
            <button class="rounded-full bg-surface-container px-3 py-2 text-[10px] font-semibold uppercase tracking-wider text-primary" data-action="send-max">Max</button>
          </div>
          <div id="send-usd-value" class="mt-2 text-sm text-on-surface-variant">${maskedValue(formatUsd(amount > 0 ? usdValue : 0))}</div>
          ${renderSendReserveHint(meta.symbol)}
        </div>
        <div class="mt-4 rounded-[1.25rem] bg-surface-container-low p-4">
          <div class="mb-2 text-[11px] font-semibold uppercase tracking-wider text-on-surface-variant">Recipient Address</div>
          <div class="flex items-center gap-3 rounded-xl bg-surface-container-high px-3 py-3">
            <input id="send-recipient-screen-input" list="address-book-options" class="min-w-0 flex-1 bg-transparent text-sm text-on-surface outline-none placeholder:text-on-surface-variant" placeholder="Recipient Address" value="${escapeHtml(state.sendForm.recipient)}" data-send-recipient-screen ${privateInputAttributes} />
            <datalist id="address-book-options">
              ${state.addressBook.map((entry) => `<option value="${escapeHtml(entry.address)}">${escapeHtml(entry.label)}</option>`).join("")}
            </datalist>
            <button class="flex h-8 w-8 items-center justify-center rounded-full bg-surface-container text-primary" data-action="paste-recipient">
              <span class="material-symbols-outlined text-[18px]">content_paste</span>
            </button>
          </div>
          <div id="send-recipient-error" class="mt-2 text-[11px] text-on-surface-variant">${state.sendValidation.pending ? "Checking address..." : escapeHtml(state.sendValidation.error)}</div>
          ${state.resolvedRecipient ? `<div class="mt-2 break-all text-[11px] text-primary">${escapeHtml(state.resolvedRecipient.name)} -> ${escapeHtml(state.resolvedRecipient.address)}</div>` : ""}
        </div>
        ${meta.symbol === "BTC" ? `
          <div class="mt-4 rounded-[1.25rem] bg-surface-container-low p-4">
            <div class="flex items-center justify-between">
              <span class="text-sm font-semibold text-on-surface">Coin Control</span>
              <button class="flex h-6 w-11 items-center rounded-full ${state.coinControlEnabled ? "bg-primary" : "bg-[#333333]"} p-1 transition-colors" data-action="toggle-coin-control">
                <span class="h-4 w-4 rounded-full bg-white transition-transform ${state.coinControlEnabled ? "translate-x-5" : "translate-x-0"}"></span>
              </button>
            </div>
            ${state.coinControlEnabled ? `
              <button class="mt-3 w-full rounded-full bg-surface-container-highest px-3 py-2 text-xs font-semibold text-on-surface" data-action="open-utxo-selector">
                ${state.selectedUtxos.length ? `${state.selectedUtxos.length} selected - ${selectedTotal.toFixed(8)} BTC` : "Select UTXOs"}
              </button>
            ` : ""}
          </div>
        ` : ""}
        ${renderFeeTierSelector(meta.symbol)}
        <button id="review-send-button" class="mt-auto w-full rounded-full py-3 font-headline text-base font-medium transition-all ${canReview ? "kinetic-gradient text-on-primary active:scale-95" : "bg-[#333333] text-on-surface opacity-50 cursor-not-allowed"}" data-action="review-send-transaction" ${canReview ? "" : "disabled"}>
          Review Transaction
        </button>
      </section>
    </main>
  `;
}

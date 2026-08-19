export function renderSwapScreen({
  ensureSwapAssetsValid,
  escapeHtml,
  formatAssetBalance,
  formatCompactAddress,
  getAssetBalance,
  getAssetMeta,
  getSwapQuote,
  getSwapStatusTone,
  getSwapTargetAddress,
  privateInputAttributes,
  renderAssetLogo,
  renderBackButton,
  state,
}) {
  ensureSwapAssetsValid();
  const payMeta = getAssetMeta(state.swapPayAsset);
  const receiveMeta = getAssetMeta(state.swapReceiveAsset);
  const swapAmount = state.swapAmount.trim();
  const availableBalance = getAssetBalance(state.swapPayAsset);
  const parsedAmount = Number(swapAmount);
  const hasAmount = swapAmount !== "" && Number.isFinite(parsedAmount);
  const exceedsBalance = hasAmount && parsedAmount > availableBalance;
  const amountClasses = exceedsBalance ? "text-error" : "text-on-surface";
  const payFieldClasses = exceedsBalance ? "ring-1 ring-error/70" : "";
  const quote = getSwapQuote();
  const toAddress = getSwapTargetAddress(state.swapReceiveAsset);
  const refundAddress = getSwapTargetAddress(state.swapPayAsset);

  if (state.swapStep === "review" && quote) {
    return `
      <main class="mx-auto flex h-screen w-full max-w-[380px] flex-col px-4 pb-[64px] pt-7">
        ${renderBackButton("swap-back-to-quote")}
        <div class="pt-10 text-center">
          <div class="text-sm text-on-surface-variant">Review Swap</div>
          <div class="mt-3 font-headline text-3xl font-medium text-on-surface">${escapeHtml(swapAmount)} ${escapeHtml(state.swapPayAsset)}</div>
          <div class="mt-2 text-sm text-primary">≈ ${(Number(state.swapAmount || 0) * Number(quote.rate || 0)).toFixed(6)} ${escapeHtml(state.swapReceiveAsset)}</div>
        </div>
        <div class="mt-6 space-y-3 rounded-[1.35rem] bg-surface-container-low p-4 text-sm">
          <div class="flex justify-between gap-3"><span class="text-on-surface-variant">You send</span><span class="text-right text-on-surface">${escapeHtml(swapAmount)} ${escapeHtml(state.swapPayAsset)}</span></div>
          <div class="flex justify-between gap-3"><span class="text-on-surface-variant">You receive</span><span class="text-right text-on-surface">≈ ${(Number(state.swapAmount || 0) * Number(quote.rate || 0)).toFixed(6)} ${escapeHtml(state.swapReceiveAsset)}</span></div>
          <div class="flex justify-between gap-3"><span class="text-on-surface-variant">Your ${escapeHtml(state.swapReceiveAsset)} address</span><span class="max-w-[180px] text-right text-on-surface">${escapeHtml(formatCompactAddress(toAddress))}</span></div>
          <div class="flex justify-between gap-3"><span class="text-on-surface-variant">Refund ${escapeHtml(state.swapPayAsset)} address</span><span class="max-w-[180px] text-right text-on-surface">${escapeHtml(formatCompactAddress(refundAddress))}</span></div>
          <div class="flex justify-between gap-3"><span class="text-on-surface-variant">Rate</span><span class="text-right text-on-surface">1 ${escapeHtml(quote.fromSymbol)} ≈ ${Number(quote.rate || 0).toFixed(6)} ${escapeHtml(quote.toSymbol)}</span></div>
          <div class="flex justify-between gap-3"><span class="text-on-surface-variant">Provider</span><span class="text-right text-on-surface">SideShift fixed quote</span></div>
        </div>
        <div class="mt-4 rounded-[1.15rem] bg-surface-container px-4 py-3 text-xs leading-5 text-on-surface-variant">
          SideShift creates the swap order. Vaulted then broadcasts your ${escapeHtml(state.swapPayAsset)} deposit to the SideShift deposit address.
        </div>
        <button class="mt-auto w-full rounded-full kinetic-gradient py-3 font-headline text-base font-medium text-on-primary active:scale-95" data-action="confirm-swap">
          Confirm Swap
        </button>
      </main>
    `;
  }

  if (state.swapStep === "status" && state.swapOrder) {
    const status = state.swapStatus || "waiting";
    return `
      <main class="mx-auto flex h-screen w-full max-w-[380px] flex-col px-4 pb-[64px] pt-7">
        ${renderBackButton("swap-back-to-dashboard")}
        <div class="pt-10 text-center">
          <div class="text-sm text-on-surface-variant">Swap initiated</div>
          <div class="mt-3 font-headline text-2xl font-medium text-on-surface">${escapeHtml(state.swapPayAsset)} -> ${escapeHtml(state.swapReceiveAsset)}</div>
          <div class="mt-2 text-xs text-on-surface-variant">Shift ID: ${escapeHtml(state.swapOrder.id)}</div>
        </div>
        <div class="mt-6 space-y-3 rounded-[1.35rem] bg-surface-container-low p-4 text-sm">
          <div class="flex justify-between gap-3"><span class="text-on-surface-variant">Status</span><span class="${getSwapStatusTone(status)}">${escapeHtml(status)}</span></div>
          <div class="flex justify-between gap-3"><span class="text-on-surface-variant">Deposit amount</span><span class="text-right text-on-surface">${escapeHtml(state.swapOrder.depositAmount)} ${escapeHtml(state.swapPayAsset)}</span></div>
          <div class="flex justify-between gap-3"><span class="text-on-surface-variant">Expected receive</span><span class="text-right text-on-surface">${escapeHtml(state.swapOrder.settleAmount)} ${escapeHtml(state.swapReceiveAsset)}</span></div>
          <div class="flex justify-between gap-3"><span class="text-on-surface-variant">Deposit address</span><span class="max-w-[170px] text-right text-on-surface">${escapeHtml(formatCompactAddress(state.swapOrder.depositAddress))}</span></div>
          ${state.swapBroadcastTxId ? `<div class="flex justify-between gap-3"><span class="text-on-surface-variant">Broadcast tx</span><span class="max-w-[170px] text-right text-on-surface">${escapeHtml(formatCompactAddress(state.swapBroadcastTxId))}</span></div>` : ""}
        </div>
        <div class="mt-4 text-center text-[11px] text-on-surface-variant">Status refreshes every 10 seconds.</div>
        <button class="mt-4 rounded-full bg-surface-container-highest py-3 font-headline text-sm font-bold text-on-surface" data-action="open-swap-status-link">
          Open SideShift Status
        </button>
        <button class="mt-3 rounded-full kinetic-gradient py-3 font-headline text-base font-medium text-on-primary active:scale-95" data-action="refresh-swap-status">
          Refresh Status
        </button>
      </main>
    `;
  }

  return `
    <main class="mx-auto flex h-screen w-full max-w-[380px] flex-col px-3 pb-[64px] pt-7">
      <div class="mb-4">
        <h2 class="font-headline text-xl font-medium tracking-tight">Swap</h2>
      </div>
      <div class="flex flex-1 flex-col">
        <section class="rounded-[1.35rem] bg-surface-container-low p-4 ${payFieldClasses}">
          <div class="mb-3 flex items-center justify-between">
            <span class="font-label text-[10px] font-semibold uppercase tracking-[0.18em] text-on-surface-variant">You Pay</span>
            <button id="swap-pay-trigger" class="flex items-center gap-2 rounded-full bg-surface-container px-2 py-1.5" data-swap-dropdown-trigger="pay">
              ${renderAssetLogo(payMeta.key, 18)}
              <span class="font-label text-[10px] font-semibold uppercase tracking-wider text-on-surface">${payMeta.symbol}</span>
              <span class="material-symbols-outlined text-sm text-on-surface-variant">expand_more</span>
            </button>
          </div>
          <input
            class="w-full bg-transparent font-headline text-4xl font-medium tracking-tight outline-none placeholder:text-on-surface-variant/40 ${amountClasses}"
            type="number"
            min="0"
            step="any"
            inputmode="decimal"
            placeholder="0.00"
            value="${escapeHtml(swapAmount)}"
            data-swap-amount
            ${privateInputAttributes}
          />
          <div id="swap-balance-label" class="mt-2 text-[11px] font-normal ${exceedsBalance ? "text-error" : "text-on-surface-variant"}">Balance: ${formatAssetBalance(state.swapPayAsset)}</div>
        </section>
        <div class="flex h-14 shrink-0 items-center justify-center">
          <button class="flex h-11 w-11 items-center justify-center rounded-full border border-outline-variant/20 bg-surface-container-highest text-primary active:scale-95" data-action="swap-assets">
            <span class="material-symbols-outlined">swap_vert</span>
          </button>
        </div>
        <section class="rounded-[1.35rem] bg-surface-container-low p-4">
          <div class="mb-3 flex items-center justify-between">
            <span class="font-label text-[10px] font-semibold uppercase tracking-[0.18em] text-on-surface-variant">You Receive</span>
            <button id="swap-receive-trigger" class="flex items-center gap-2 rounded-full bg-surface-container px-2 py-1.5" data-swap-dropdown-trigger="receive">
              ${renderAssetLogo(receiveMeta.key, 18)}
              <span class="font-label text-[10px] font-semibold uppercase tracking-wider text-on-surface">${receiveMeta.symbol}</span>
              <span class="material-symbols-outlined text-sm text-on-surface-variant">expand_more</span>
            </button>
          </div>
          <div
            id="swap-receive-output"
            class="w-full bg-transparent font-headline text-4xl font-medium tracking-tight text-primary outline-none"
          ><span id="swap-receive-amount">${escapeHtml(state.swapReceiveAmount || "0.00")}</span></div>
          <div id="swap-quote-loading" style="display:none;font-size:12px;color:#adaaaa;" class="mt-4 text-center">
            Fetching quote...
          </div>
          <div id="swap-quote-rate" style="font-size:12px;color:#adaaaa;" class="mt-4 text-center"></div>
          <div id="swap-quote-limits" class="mt-2 text-center text-[11px] text-on-surface-variant"></div>
          <div id="swap-quote-hint" class="hidden"></div>
        </section>
          <button id="review-swap-btn" class="mt-auto w-full rounded-full py-3 font-headline text-base font-medium transition-all cursor-not-allowed bg-[#333333] text-on-surface opacity-50" data-action="review-swap" disabled>
            Review Swap
          </button>
      </div>
    </main>
  `;
}

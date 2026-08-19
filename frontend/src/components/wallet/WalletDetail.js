export function renderDashboardScreen({
  defaultTokenOrder,
  computePortfolioTotal,
  escapeHtml,
  formatAssetBalance,
  formatUsd,
  getAssetBalance,
  getEnabledTokens,
  maskedValue,
  renderAssetCard,
  renderUserMenu,
  state,
}) {
  const activeWallet = state.wallets.find((wallet) => wallet.name === state.activeWalletId) || state.wallets[0];
  const watchOnly = Boolean(activeWallet?.watchOnly);
  const enabledTokens = getEnabledTokens();
  const portfolioValue = computePortfolioTotal();
  state.portfolioTotal = portfolioValue;
  const portfolioChangeUsd = enabledTokens.reduce((sum, token) => {
    const key = token.symbol.toLowerCase();
    const amount = getAssetBalance(token.symbol);
    const price = Number(state.marketData[key]?.price ?? 0);
    const changePct = Number(state.marketData[key]?.change24h ?? 0);
    return sum + (amount * price * changePct / 100);
  }, 0);
  const portfolioChangePct = portfolioValue > 0 ? (portfolioChangeUsd / portfolioValue) * 100 : 0;
  const isPositiveChange = portfolioChangeUsd > 0;
  const totalChangeLabel = `${isPositiveChange ? "+" : portfolioChangeUsd < 0 ? "-" : ""}$${Math.abs(portfolioChangeUsd).toFixed(2)} (${portfolioChangePct > 0 ? "+" : portfolioChangePct < 0 ? "-" : ""}${Math.abs(portfolioChangePct).toFixed(2)}%)`;
  const totalChangeClasses = isPositiveChange ? "bg-emerald-500/15 text-emerald-300" : portfolioChangeUsd < 0 ? "bg-red-500/15 text-red-300" : "bg-surface-container-low text-on-surface-variant";
  const hasPortfolioBalance = portfolioValue > 0;
  const sortedTokens = [...enabledTokens].sort((left, right) => {
    const leftBalance = getAssetBalance(left.symbol);
    const rightBalance = getAssetBalance(right.symbol);
    const leftValue = leftBalance * Number(state.marketData[left.symbol.toLowerCase()]?.price ?? 0);
    const rightValue = rightBalance * Number(state.marketData[right.symbol.toLowerCase()]?.price ?? 0);
    const leftHas = leftBalance > 0;
    const rightHas = rightBalance > 0;
    if (leftHas && rightHas) {
      return rightValue - leftValue;
    }
    if (leftHas) {
      return -1;
    }
    if (rightHas) {
      return 1;
    }
    return defaultTokenOrder.indexOf(left.symbol) - defaultTokenOrder.indexOf(right.symbol);
  });

  return `
      <main class="mx-auto flex h-screen w-full max-w-[380px] flex-col px-3 pb-[64px] pt-7">
      <section class="shrink-0">
        <div class="relative mb-3 flex items-center justify-between">
          <button class="flex h-9 w-9 items-center justify-center rounded-full bg-surface-container-low text-on-surface-variant active:scale-95" data-action="toggle-user-menu">
            <span class="material-symbols-outlined text-[20px] leading-none">person</span>
          </button>
          <button class="flex h-9 w-9 items-center justify-center rounded-full bg-surface-container-low text-on-surface-variant transition-colors hover:text-primary active:scale-95" data-action="lock-wallet">
            <span class="material-symbols-outlined text-[20px] leading-none">lock</span>
          </button>
          ${renderUserMenu()}
        </div>
        <div class="flex flex-col items-center text-center">
          <h2 id="portfolio-total" class="value-pulse font-headline text-[2.45rem] font-medium tracking-tight text-on-surface">${maskedValue(formatUsd(portfolioValue))}</h2>
        ${hasPortfolioBalance ? `
            <div class="mt-3 inline-flex rounded-full px-3 py-1 text-[10px] font-semibold ${totalChangeClasses}">
              ${totalChangeLabel}
            </div>
        ` : ""}
        </div>
      </section>

      <section class="mt-6 flex shrink-0 items-center justify-center gap-1.75">
        ${[
          ...(watchOnly ? [] : [["send", "north_east", "Send"]]),
          ["open-swap", "swap_horiz", "Swap"],
          ["receive", "south_west", watchOnly ? "Watch-Only" : "Receive"],
        ]
          .map(
            ([action, icon, label]) => `
              <button class="action-icon-button text-primary active:scale-95" data-action="${action}" aria-label="${label}" title="${label}">
                <span class="material-symbols-outlined text-[1rem]">${icon}</span>
              </button>
            `
          )
          .join("")}
      </section>
      ${state.pnlSummary.length ? `
        <section class="mt-4 shrink-0 rounded-[1rem] bg-surface-container-low p-3">
          <div class="mb-2 text-[11px] font-semibold uppercase tracking-wider text-on-surface-variant">P&amp;L</div>
          <div class="space-y-2">
            ${state.pnlSummary.map((row) => `
              <div class="grid grid-cols-4 gap-2 text-[11px]">
                <span class="font-semibold text-on-surface">${escapeHtml(row.symbol)}</span>
                <span class="text-on-surface-variant">${Number(row.avgBuyPrice || 0).toFixed(2)}</span>
                <span class="${Number(row.realizedPnl || 0) >= 0 ? "text-emerald-300" : "text-red-300"}">${Number(row.realizedPnl || 0).toFixed(2)}</span>
                <span class="${Number(row.unrealizedPnl || 0) >= 0 ? "text-emerald-300" : "text-red-300"}">${Number(row.unrealizedPnl || 0).toFixed(2)}</span>
              </div>
            `).join("")}
          </div>
        </section>
      ` : ""}

      <section class="mt-6 flex min-h-0 flex-1 flex-col">
        <div class="mb-[6px] flex shrink-0 items-center justify-between">
          <h3 class="font-headline text-base font-bold text-on-surface">Assets</h3>
          <span class="material-symbols-outlined text-base text-on-surface-variant">chevron_right</span>
        </div>
        <div class="assets-list-container min-h-0 flex-1 overflow-y-auto [scrollbar-width:none] [-ms-overflow-style:none]">
          <div id="assets-list" class="flex min-h-full flex-col gap-[6px]">
              ${sortedTokens.map((token) => renderAssetCard(
                token.symbol.toLowerCase(),
                token.name,
                maskedValue(formatAssetBalance(token.symbol)),
                formatUsd(state.marketData[token.symbol.toLowerCase()]?.price ?? 0),
                Number(state.marketData[token.symbol.toLowerCase()]?.change24h ?? 0),
              )).join("")}
            <button class="px-0 py-3 text-center text-[13px] text-on-surface-variant" data-action="open-manage-tokens">Manage Tokens</button>
          </div>
        </div>
      </section>
    </main>
  `;
}

export function renderAssetCard({
  escapeHtml,
  key,
  renderAssetLogo,
  title,
  subtitle,
  value,
  change,
}) {
  const changeClasses = change >= 0 ? "text-emerald-300" : "text-red-300";
  const changeLabel = `${change >= 0 ? "+" : ""}${change.toFixed(2)}%`;
  const symbol = String(key || "").toUpperCase();
  const safeKey = escapeHtml(key);
  const safeSymbol = escapeHtml(symbol);
  return `
    <div class="asset-card-soft flex w-full cursor-pointer items-center justify-between rounded-[1.15rem] px-3 py-2 text-left active:scale-[0.995]" data-asset="${safeKey}">
      <div class="flex min-w-0 items-center gap-3">
        <div class="flex h-9 w-9 shrink-0 items-center justify-center rounded-full bg-surface-container/80">
          ${renderAssetLogo(key, 26)}
        </div>
        <div class="min-w-0">
          <p class="font-body text-[13px] font-medium text-on-surface">${escapeHtml(title)}</p>
          <p class="font-label text-[11px] text-on-surface-variant" data-asset-balance="${safeSymbol}">${escapeHtml(subtitle)}</p>
        </div>
      </div>
      <div class="shrink-0 text-right">
        <p class="font-headline text-[13px] font-medium text-on-surface" data-price data-asset-price="${safeSymbol}" data-symbol="${safeSymbol}">${escapeHtml(value)}</p>
        <p class="mt-0.5 text-[10px] ${changeClasses}" data-price-change="${safeSymbol}" data-symbol="${safeSymbol}">${escapeHtml(changeLabel)}</p>
      </div>
    </div>
  `;
}

export function renderAssetDetailScreen({
  buildChartSvg,
  escapeHtml,
  formatChartTimestamp,
  formatTransactionAmount,
  formatUsd,
  getAssetMeta,
  getDisplayedChartPoint,
  getTransactionsForSymbol,
  isTransactionPending,
  isTransferSupported,
  renderAssetLogo,
  renderBackButton,
  renderTxHistory,
  state,
}) {
  const meta = getAssetMeta();
  const activeWallet = state.wallets.find((wallet) => wallet.name === state.activeWalletId) || state.wallets[0];
  const watchOnly = Boolean(activeWallet?.watchOnly);
  const assetState = state.marketData[meta.key];
  const transactions = getTransactionsForSymbol(meta.symbol);
  const visibleTransactions = state.transactionFilter === "pending"
    ? transactions.filter(isTransactionPending)
    : transactions;
  const isPositive = Number(assetState.change24h ?? 0) >= 0;
  const change = `${isPositive ? "+" : ""}${Number(assetState.change24h ?? 0).toFixed(2)}%`;
  const changeClasses = isPositive
    ? "bg-emerald-500/15 text-emerald-300"
    : "bg-red-500/15 text-red-300";
  const chartPrices = assetState.chart[state.assetRange] ?? [];
  const chartDirectionPositive = chartPrices.length > 1
    ? Number(chartPrices[chartPrices.length - 1][1]) >= Number(chartPrices[0][1])
    : isPositive;
  const chartMarkup = chartPrices.length
    ? buildChartSvg(chartPrices, chartDirectionPositive)
    : assetState.loading
      ? `<div class="flex h-full items-center justify-center text-xs text-on-surface-variant">Loading chart...</div>`
      : buildChartSvg(chartPrices, chartDirectionPositive);
  const displayedPoint = getDisplayedChartPoint(chartPrices);
  const displayedPrice = displayedPoint ? formatUsd(displayedPoint[1]) : formatUsd(assetState.price);
  const displayedTimestamp = displayedPoint ? formatChartTimestamp(displayedPoint[0]) : "Current price";
  const actionButtons = isTransferSupported(meta.symbol)
    ? [
      ...(watchOnly ? [] : [["send", "north_east", "Send"]]),
      ["receive", "south_west", "Receive"],
      ["open-swap", "swap_horiz", "Swap"],
    ]
    : [];

  return `
    <main class="relative mx-auto flex h-screen w-full max-w-[380px] flex-col px-3 pb-[64px] pt-6">
      ${renderBackButton()}
      <section class="mb-4 shrink-0 flex items-start justify-between pt-8">
        <div class="h-10 w-10"></div>
        <div class="flex-1 text-center">
          <div class="mb-2 inline-flex h-12 w-12 items-center justify-center rounded-full bg-surface-container-low">
            ${renderAssetLogo(meta.key, 32)}
          </div>
          <h2 class="font-headline text-2xl font-medium tracking-tight text-on-surface">${escapeHtml(meta.title)}</h2>
          <div class="mt-2 font-headline text-3xl font-medium tracking-tight text-on-surface">${displayedPrice}</div>
          <div class="mt-1 text-[11px] text-on-surface-variant">${displayedTimestamp}</div>
          <div class="mt-2 inline-flex rounded-full px-3 py-1 text-[10px] font-semibold uppercase tracking-wider ${changeClasses}">
            ${change}
          </div>
        </div>
        <div class="h-10 w-10"></div>
      </section>

      <div class="asset-detail-scroll min-h-0 flex-1 overflow-y-auto [scrollbar-width:none] [-ms-overflow-style:none]">
        <section class="mb-3 shrink-0">
          <div class="h-[160px] w-full overflow-hidden" data-chart-hover>
            ${chartMarkup}
          </div>
        </section>

        <section class="mb-4 shrink-0">
          <div class="grid grid-cols-6 gap-1">
            ${["1H", "1D", "1W", "1M", "YTD", "ALL"]
              .map(
                (tab) => `
                  <button class="rounded-full px-2 py-1.5 text-[10px] font-semibold uppercase tracking-wider ${
                    state.assetRange === tab ? "bg-surface-container text-on-surface" : "text-on-surface-variant"
                  }" data-chart-range="${tab}">
                    ${tab}
                  </button>
                `
              )
              .join("")}
          </div>
        </section>

        ${actionButtons.length ? `
        <section class="mb-4 flex shrink-0 items-center justify-center gap-1.75">
          ${actionButtons
            .map(
              ([action, assetIcon, label]) => `
                <button class="action-icon-button text-primary active:scale-95" data-action="${action}" aria-label="${label}" title="${label}">
                  <span class="material-symbols-outlined text-[1rem]">${assetIcon}</span>
                </button>
              `
            )
            .join("")}
        </section>
        ` : ""}

        ${renderTxHistory({
          escapeHtml,
          formatTransactionAmount,
          formatUsd,
          isTransactionPending,
          meta,
          state,
          transactions,
          visibleTransactions,
        })}
      </div>
    </main>
  `;
}

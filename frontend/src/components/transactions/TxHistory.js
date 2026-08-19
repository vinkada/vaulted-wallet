export function renderTxHistory({
  escapeHtml,
  formatTransactionAmount,
  formatUsd,
  isTransactionPending,
  meta,
  state,
  transactions,
  visibleTransactions,
}) {
  return `
    <section class="pb-4">
      <div class="mb-3 flex items-center justify-between gap-3">
        <div class="font-headline text-base font-bold text-on-surface">Transactions</div>
        <div class="inline-flex rounded-full bg-surface-container-low p-1 text-[10px] font-semibold uppercase tracking-wider">
          <button class="rounded-full px-3 py-1 ${state.transactionFilter === "all" ? "bg-surface-container text-on-surface" : "text-on-surface-variant"}" data-action="transactions-all">All</button>
          <button class="rounded-full px-3 py-1 ${state.transactionFilter === "pending" ? "bg-surface-container text-on-surface" : "text-on-surface-variant"}" data-action="transactions-pending">Pending</button>
        </div>
      </div>
      ${visibleTransactions.length ? `
        <div class="space-y-2">
          ${visibleTransactions.map((tx) => {
            const isSent = tx.type === "sent";
            const price = Number(state.marketData[meta.key]?.price ?? 0);
            const usdValue = state.hideBalances ? "••••••" : formatUsd(Number(tx.amount) * price || 0);
            const amountLabel = state.hideBalances ? `•••••• ${tx.symbol}` : `${isSent ? "-" : "+"}${formatTransactionAmount(tx.amount)} ${tx.symbol}`;
            const txIndex = transactions.findIndex((entry) => entry.txId === tx.txId);
            const canBump = false;
            return `
              <button class="flex w-full flex-col rounded-[1rem] bg-surface-container-low px-3 py-3 text-left" data-action="open-transaction" data-tx-index="${txIndex}" data-tx-symbol="${escapeHtml(tx.symbol)}">
                <div class="flex items-center justify-between">
                  <div class="flex items-center gap-2">
                    <span class="text-sm ${isSent ? "text-red-300" : "text-emerald-300"}">${isSent ? "↑" : "↓"}</span>
                    <span class="text-sm font-semibold text-on-surface">${isSent ? "Sent" : "Received"}</span>
                  </div>
                  <div class="text-right">
                    <div class="text-sm font-semibold text-on-surface">${escapeHtml(amountLabel)}</div>
                    <div class="text-[11px] text-on-surface-variant">${escapeHtml(usdValue)}</div>
                  </div>
                </div>
                <div class="mt-2 text-[11px] text-on-surface-variant">${isSent ? "To" : "From"}: ${escapeHtml(tx.address)}</div>
                ${tx.label ? `<div class="mt-1 text-[11px] text-primary">${escapeHtml(tx.label)}</div>` : ""}
                <span class="mt-2 w-fit rounded-full bg-surface-container-highest px-3 py-1 text-[10px] font-semibold uppercase tracking-wider text-on-surface" data-action="edit-tx-label" data-txid="${escapeHtml(tx.txId)}">Label</span>
                ${canBump ? `
                  <div class="mt-3 flex flex-wrap gap-2">
                    <span class="w-fit rounded-full bg-primary/15 px-3 py-1 text-[10px] font-semibold uppercase tracking-wider text-primary" data-action="bump-btc-fee" data-txid="${escapeHtml(tx.txId)}">Bump Fee</span>
                    <span class="w-fit rounded-full bg-primary/15 px-3 py-1 text-[10px] font-semibold uppercase tracking-wider text-primary" data-action="cpfp-btc-fee" data-txid="${escapeHtml(tx.txId)}">Speed Up (CPFP)</span>
                  </div>
                ` : ""}
              </button>
            `;
          }).join("")}
        </div>
      ` : `
        <div class="flex min-h-[120px] items-center justify-center text-sm text-on-surface-variant">${state.transactionFilter === "pending" ? "No pending transactions" : "No transactions yet"}</div>
      `}
    </section>
  `;
}

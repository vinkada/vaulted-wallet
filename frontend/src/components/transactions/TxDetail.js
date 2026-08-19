export function renderTxDetail({
  escapeHtml,
  formatTransactionAmount,
  formatTransactionDate,
  formatTransactionFeeLabel,
  getTransactionExplorerUrl,
  getTransactionsForSymbol,
  renderBackButton,
  state,
}) {
  const tx = getTransactionsForSymbol(state.modal.symbol)[state.modal.index];
  if (!tx) {
    return "";
  }

  const isSent = tx.type === "sent";
  const explorerUrl = getTransactionExplorerUrl(tx);
  const formattedDate = formatTransactionDate(tx.timestamp);
  const shortTxId = tx.txId.length > 14 ? `${tx.txId.slice(0, 4)}...${tx.txId.slice(-4)}` : tx.txId;

  return `
    <div class="fixed inset-0 z-[60] flex items-center justify-center bg-black/70 px-4">
      <div class="relative w-full max-w-[385px] rounded-[1.5rem] bg-surface-container p-4">
        ${renderBackButton("modal-back")}
        <div class="pt-2 text-center">
          <div class="text-sm text-on-surface-variant">${isSent ? "Sent" : "Received"}</div>
          <div class="mt-2 font-headline text-3xl font-medium text-on-surface">${escapeHtml(`${isSent ? "-" : "+"}${formatTransactionAmount(tx.amount)} ${tx.symbol}`)}</div>
        </div>
        <div class="mt-5 space-y-3 rounded-[1.25rem] bg-surface-container-high p-4 text-sm">
          <div class="flex justify-between"><span class="text-on-surface-variant">Date</span><span class="text-on-surface">${escapeHtml(formattedDate)}</span></div>
          <div class="flex justify-between"><span class="text-on-surface-variant">Status</span><span class="${tx.status === "confirmed" ? "text-emerald-300" : "text-yellow-300"}">${tx.status === "confirmed" ? "Confirmed ✓" : "Pending"}</span></div>
          <div class="flex justify-between gap-3"><span class="text-on-surface-variant">${isSent ? "To" : "From"}</span><span class="max-w-[190px] text-right text-on-surface">${escapeHtml(tx.address)}</span></div>
          <div class="flex justify-between gap-3"><span class="text-on-surface-variant">Tx ID</span><button class="max-w-[190px] text-right text-primary" data-action="open-transaction-link" data-tx-url="${escapeHtml(explorerUrl)}">${escapeHtml(shortTxId)} →</button></div>
          <div class="flex justify-between"><span class="text-on-surface-variant">Fee</span><span class="text-on-surface">${escapeHtml(formatTransactionFeeLabel(tx))}</span></div>
          <div class="flex justify-between"><span class="text-on-surface-variant">Network</span><span class="text-on-surface">${escapeHtml(tx.network)}</span></div>
        </div>
        <button class="mt-5 w-full rounded-full bg-surface-container-highest py-3 font-headline text-sm font-bold text-on-surface" data-action="close-modal">Close</button>
      </div>
    </div>
  `;
}

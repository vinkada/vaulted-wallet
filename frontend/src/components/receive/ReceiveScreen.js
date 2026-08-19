export function renderReceiveScreen({
  escapeHtml,
  getAssetMeta,
  renderAssetLogo,
  renderBackButton,
  sensitiveBlurClass,
  state,
}) {
  const meta = getAssetMeta(state.modal.assetKey);
  const address = meta.address ?? "Unavailable";
  const shortAddress = address.length > 24 ? `${address.slice(0, 14)}...${address.slice(-8)}` : address;
  const blurClass = sensitiveBlurClass();

  return `
    <div class="fixed inset-0 z-[60] flex items-center justify-center bg-black/70 px-4">
      <div class="relative w-full max-w-[385px] rounded-[1.5rem] bg-surface-container p-4 text-center">
        ${renderBackButton("modal-back")}
        <div class="text-xs text-on-surface-variant">Receive</div>
        <div class="mt-1 flex items-center justify-center gap-3 pl-8">
          ${renderAssetLogo(meta.key, 32)}
          <h3 class="font-headline text-lg font-extrabold text-on-surface">${escapeHtml(meta.title)}</h3>
        </div>
        <div class="mt-4 flex justify-center">
          <div class="qr-placeholder flex h-[150px] w-[150px] items-center justify-center rounded-xl bg-white p-2 ${blurClass}" data-qr-data="${escapeHtml(address)}" aria-label="${escapeHtml(meta.title)} address QR code"></div>
        </div>
        <div class="copyable mt-4 rounded-xl bg-surface-container-high px-4 py-3 font-mono text-xs text-on-surface ${blurClass}">${escapeHtml(shortAddress)}</div>
        ${!state.screenshotProtection ? `
          <button class="mt-3 rounded-full bg-surface-container-highest px-4 py-2 text-[11px] font-semibold uppercase tracking-wide text-on-surface active:scale-[0.98]" data-action="toggle-reveal-sensitive">
            ${state.revealSensitive ? "Hide Details" : "Reveal Details"}
          </button>
        ` : ""}
        <div class="mt-4 grid grid-cols-2 gap-3">
          <button class="rounded-full kinetic-gradient py-3 font-headline text-sm font-bold text-on-primary" data-action="copy-address">Copy Address</button>
          <button class="rounded-full bg-surface-container-highest py-3 font-headline text-sm font-bold text-on-surface" data-action="close-modal">Close</button>
        </div>
      </div>
    </div>
  `;
}

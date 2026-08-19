export function renderDragRegion({ screens, state }) {
  if (![screens.dashboard, screens.swap, screens.settings].includes(state.screen)) {
    return "";
  }

  return `<div data-tauri-drag-region class="fixed left-1/2 top-0 z-[9999] h-[28px] w-full max-w-[960px] -translate-x-1/2"></div>`;
}

export function renderToast({ escapeHtml, state }) {
  if (!state.toast) {
    return "";
  }

  return `
    <div class="glass-card fixed bottom-4 left-1/2 z-[70] -translate-x-1/2 rounded-full px-4 py-2 text-xs text-on-surface shadow-lg">
      ${escapeHtml(state.toast)}
    </div>
  `;
}

export function renderStatus() {
  return "";
}

export function renderBottomNav({ getActiveBottomNavTab, screens, state }) {
  if ([screens.startup, screens.pin, screens.recovery, screens.restore, screens.manageTokens, screens.sendSelect, screens.sendForm, screens.sendReview, screens.sendSuccess].includes(state.screen)) {
    return "";
  }

  const activeTab = getActiveBottomNavTab();
  const activeVault = activeTab === "vault";
  const activeSwap = activeTab === "swap";
  const activeSettings = activeTab === "settings";

  return `
    <nav id="bottom-nav" class="matte-nav fixed bottom-0 left-1/2 z-50 flex h-[56px] w-full max-w-[960px] -translate-x-1/2 pb-1 backdrop-blur-2xl">
      <button class="${activeVault ? "footer-icon-active text-primary" : "footer-icon-idle text-on-surface-variant"} flex h-full w-1/3 cursor-pointer items-center justify-center transition-all duration-200" data-action="go-dashboard" aria-label="Vault">
        <span class="material-symbols-outlined ${activeVault ? "filled" : ""} text-[1.05rem]">shield</span>
      </button>
      <button class="${activeSwap ? "footer-icon-active text-primary" : "footer-icon-idle text-on-surface-variant"} flex h-full w-1/3 cursor-pointer items-center justify-center transition-all duration-200" data-action="open-swap" aria-label="Swap">
        <span class="material-symbols-outlined ${activeSwap ? "filled" : ""} text-[1.05rem]">swap_horiz</span>
      </button>
      <button class="${activeSettings ? "footer-icon-active text-primary" : "footer-icon-idle text-on-surface-variant"} flex h-full w-1/3 cursor-pointer items-center justify-center transition-all duration-200" data-action="open-settings" aria-label="Settings">
        <span class="material-symbols-outlined ${activeSettings ? "filled" : ""} text-[1.05rem]">settings</span>
      </button>
    </nav>
  `;
}

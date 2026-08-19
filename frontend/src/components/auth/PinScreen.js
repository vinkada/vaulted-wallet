export function renderStartup({ state }) {
  return `
    <main class="mx-auto flex h-screen w-full max-w-[380px] flex-col px-5 pb-[92px] pt-8">
      <div class="flex justify-end">
        <button class="matte-icon-button flex h-9 w-9 items-center justify-center rounded-full ${state.screenshotProtection ? "text-primary" : "text-on-surface-variant"}" data-action="toggle-screenshot-protection" title="Toggle streamproof mode" aria-label="Toggle streamproof mode">
          <span class="material-symbols-outlined text-[18px]">${state.screenshotProtection ? "visibility_off" : "visibility"}</span>
        </button>
      </div>
      <section class="flex flex-1 flex-col items-center justify-center text-center">
        <h1 class="font-headline text-5xl font-semibold text-primary" style="letter-spacing:0.16em;margin-right:-0.16em;">VAULTED</h1>
      </section>
      <footer class="w-full space-y-3">
        <button class="liquid-primary-button button-compact w-full font-headline font-medium text-on-primary-container transition-all duration-200 active:scale-95" data-action="start-create">
          Create Wallet
        </button>
        <button class="glass-card button-compact w-full font-headline font-medium text-on-surface transition-all duration-200 active:scale-95" data-action="start-import">
          Import Wallet
        </button>
      </footer>
    </main>
  `;
}

export function renderPinScreen({
  escapeHtml,
  getPinStrength,
  privateInputAttributes,
  renderBackButton,
  state,
}) {
  const isCreateFlow = !state.isLocked;
  const strength = getPinStrength(state.pin);
  const canContinue = state.pin.length >= 6;
  const progress = isCreateFlow
    ? `
      <div class="mb-4 flex items-center justify-center gap-2">
        <div class="h-[3px] w-[60px] rounded-full bg-primary"></div>
        <div class="h-[3px] w-[60px] rounded-full bg-[#333333]"></div>
        <div class="h-[3px] w-[60px] rounded-full bg-[#333333]"></div>
      </div>
    `
    : "";

  return `
    <main class="relative mx-auto flex h-screen w-full max-w-[380px] flex-col overflow-hidden px-4 pb-5 pt-6">
      ${state.isLocked ? "" : renderBackButton()}
      <div class="shrink-0 w-full pt-3 text-center">
        ${progress}
        <h2 class="font-headline text-[1.7rem] font-extrabold tracking-tight text-on-background">${state.isLocked ? "Enter PIN to unlock" : "Create your PIN"}</h2>
        <p class="mx-auto mt-2 max-w-[250px] text-[0.72rem] text-on-surface-variant">
          ${state.isLocked ? "Enter your password to unlock the vault and continue." : "Choose a strong password to secure your vault."}
        </p>
      </div>
      <div class="flex min-h-0 flex-1 flex-col justify-center">
        <div class="mx-auto w-full max-w-[280px]">
          <input
            id="${state.isLocked ? "lock-pin-input" : "pin-password-input"}"
            class="w-full rounded-[1.25rem] border border-[#333333] bg-surface-container px-4 py-3 text-center font-body text-base font-medium text-on-surface placeholder:text-on-surface-variant outline-none transition focus:border-primary/60"
            type="password"
            minlength="6"
            maxlength="20"
            placeholder="Enter PIN"
            ${privateInputAttributes}
          />
          ${isCreateFlow ? `
            <div class="mt-4 px-1">
              <div class="h-[4px] w-full overflow-hidden rounded-[2px] bg-[#222222]">
                <div
                  id="pin-strength-fill"
                  class="h-full rounded-[2px] transition-[width] duration-300 ease-in-out"
                  style="width:${strength.percentage}%;background:linear-gradient(to right, #333333, #5db2ff);"
                ></div>
              </div>
              <div id="pin-strength-label" class="mt-2 text-right text-[11px] ${strength.labelClass}">${strength.label}</div>
            </div>
            <details class="mt-4 rounded-xl border border-outline-variant/40 bg-surface-container-low px-3 py-2 text-left">
              <summary class="cursor-pointer text-[11px] font-semibold uppercase tracking-wider text-on-surface-variant">Advanced - BIP39 passphrase</summary>
              <label class="mt-3 block text-[11px] font-semibold uppercase tracking-wider text-on-surface-variant" for="create-passphrase-input">Optional passphrase</label>
              <input
                id="create-passphrase-input"
                class="mt-2 w-full rounded-xl border border-outline-variant bg-surface-container-highest px-3 py-2 text-sm text-on-surface outline-none focus:border-primary/60"
                type="password"
                placeholder="Optional"
                value="${escapeHtml(state.createPassphrase)}"
                ${privateInputAttributes}
              />
              <div class="mt-2 text-[11px] leading-5 text-error">Lose this passphrase = lose the wallet, even with the seed.</div>
            </details>
            <div class="mt-4 rounded-xl border border-outline-variant/40 bg-surface-container-low px-3 py-3 text-left">
              <div class="text-[11px] font-semibold uppercase tracking-wider text-on-surface-variant">Bitcoin address</div>
              <div class="mt-3 grid grid-cols-3 gap-2">
                <button class="rounded-full py-2 text-xs font-semibold ${state.createBtcAddressType === "taproot" ? "kinetic-gradient text-on-primary" : "bg-surface-container-highest text-on-surface"}" data-action="select-btc-taproot">Taproot</button>
                <button class="rounded-full py-2 text-xs font-semibold ${state.createBtcAddressType === "segwit" ? "kinetic-gradient text-on-primary" : "bg-surface-container-highest text-on-surface"}" data-action="select-btc-segwit">SegWit</button>
                <button class="rounded-full py-2 text-xs font-semibold ${state.createBtcAddressType === "legacy" ? "kinetic-gradient text-on-primary" : "bg-surface-container-highest text-on-surface"}" data-action="select-btc-legacy">Legacy</button>
              </div>
            </div>
          ` : ""}
        </div>
      </div>
      <div class="shrink-0 pb-4">
      ${canContinue ? `
        <button id="pin-continue-btn" class="kinetic-gradient w-full rounded-full py-3 font-headline text-sm font-extrabold text-on-primary active:scale-95">
          ${state.isLocked ? "Unlock" : "Continue"}
        </button>
      ` : `
        <button id="pin-continue-btn" class="w-full rounded-full bg-[#333333] py-3 font-headline text-sm font-extrabold text-on-surface opacity-50 cursor-not-allowed" disabled>
          ${state.isLocked ? "Unlock" : "Continue"}
        </button>
      `}
      </div>
    </main>
  `;
}

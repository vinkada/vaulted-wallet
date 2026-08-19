export function renderSecuritySettings({ state }) {
  const strength = state.pin ? "Session unlocked" : "Locked";
  return `
    <section class="settings-fade space-y-3">
      <div class="rounded-[1rem] bg-surface-container-low p-4">
        <div class="text-[11px] font-semibold uppercase tracking-wider text-on-surface-variant">Password</div>
        <div class="mt-3 grid gap-2">
          <button class="flex items-center justify-between rounded-xl bg-surface-container px-3 py-3 text-left text-sm text-on-surface" data-action="open-change-password">
            <span>Change password</span>
            <span class="material-symbols-outlined text-[18px] text-on-surface-variant">chevron_right</span>
          </button>
          <button class="flex items-center justify-between rounded-xl bg-surface-container px-3 py-3 text-left text-sm text-on-surface" data-action="toggle-reveal-sensitive">
            <span>BIP39 passphrase status</span>
            <span class="text-xs text-on-surface-variant">${state.revealSensitive ? "Visible" : "Protected"}</span>
          </button>
        </div>
      </div>
      <div class="rounded-[1rem] bg-surface-container-low p-4">
        <div class="text-[11px] font-semibold uppercase tracking-wider text-on-surface-variant">Re-authentication</div>
        <div class="mt-3 flex items-center justify-between rounded-xl bg-surface-container px-3 py-3 text-sm text-on-surface">
          <span>PIN strength</span>
          <span class="text-xs text-primary">${strength}</span>
        </div>
        <div class="mt-2 flex items-center justify-between rounded-xl bg-surface-container px-3 py-3 text-sm text-on-surface">
          <span>Critical actions</span>
          <span class="text-xs text-on-surface-variant">Full re-auth</span>
        </div>
      </div>
      <div class="rounded-[1rem] bg-surface-container-low p-4">
        <div class="text-[11px] font-semibold uppercase tracking-wider text-on-surface-variant">Privacy</div>
        <div class="mt-3 flex items-center justify-between text-sm text-on-surface">
          <span>Streamproof Mode</span>
          <button class="flex h-6 w-11 items-center rounded-full ${state.screenshotProtection ? "bg-primary" : "bg-[#333333]"} p-1 transition-colors" data-action="toggle-screenshot-protection">
            <span class="h-4 w-4 rounded-full bg-white transition-transform ${state.screenshotProtection ? "translate-x-5" : "translate-x-0"}"></span>
          </button>
        </div>
        <div class="mt-3 flex items-center justify-between text-sm text-on-surface">
          <span>Hide balances</span>
          <button class="flex h-6 w-11 items-center rounded-full ${state.hideBalances ? "bg-primary" : "bg-[#333333]"} p-1 transition-colors" data-action="toggle-hide-balances">
            <span class="h-4 w-4 rounded-full bg-white transition-transform ${state.hideBalances ? "translate-x-5" : "translate-x-0"}"></span>
          </button>
        </div>
      </div>
    </section>
  `;
}

import { renderSecuritySettings } from "./SecuritySettings.js";

const SETTINGS_TABS = [
  { key: "general", label: "General", icon: "tune" },
  { key: "security", label: "Security", icon: "lock" },
  { key: "network", label: "Network", icon: "hub" },
  { key: "tokens", label: "Tokens", icon: "token" },
  { key: "backup", label: "Backup", icon: "encrypted" },
  { key: "about", label: "About", icon: "info" },
];

export function renderSettingsPanel({
  escapeHtml,
  getAllTokens,
  getConfiguredTokens,
  idleTimeoutOptions,
  privateInputAttributes,
  renderAssetLogo,
  state,
}) {
  const active = SETTINGS_TABS.some((tab) => tab.key === state.settingsTab) ? state.settingsTab : "general";
  return `
    <main class="relative mx-auto flex h-screen w-full max-w-[960px] flex-col px-4 pb-[72px] pt-8">
      <header class="shrink-0 px-1">
        <div class="flex items-center justify-between">
          <div>
            <h1 class="font-headline text-2xl font-extrabold text-on-surface">Settings</h1>
            <p class="mt-1 text-xs text-on-surface-variant">Preferences, security, networks, tokens, and recovery.</p>
          </div>
          ${state.settingsPersisting ? `<div class="rounded-full bg-surface-container-high px-3 py-1 text-[11px] text-on-surface-variant">Saving</div>` : ""}
        </div>
      </header>
      <div class="mt-5 flex min-h-0 flex-1 flex-col gap-4 md:flex-row">
        <nav class="hidden w-[190px] shrink-0 space-y-1 md:block">
          ${SETTINGS_TABS.map((tab) => renderSettingsTabButton(tab, active, "sidebar")).join("")}
        </nav>
        <nav class="-mx-1 flex shrink-0 gap-2 overflow-x-auto px-1 pb-1 [scrollbar-width:none] [-ms-overflow-style:none] md:hidden">
          ${SETTINGS_TABS.map((tab) => renderSettingsTabButton(tab, active, "top")).join("")}
        </nav>
        <section class="settings-panel min-h-0 flex-1 overflow-y-auto pr-1 [scrollbar-width:none] [-ms-overflow-style:none]">
          ${renderSettingsTabContent(active, { escapeHtml, getAllTokens, getConfiguredTokens, idleTimeoutOptions, privateInputAttributes, renderAssetLogo, state })}
        </section>
      </div>
    </main>
  `;
}

function renderSettingsTabButton(tab, active, placement) {
  const selected = active === tab.key;
  const base = placement === "sidebar"
    ? "flex w-full items-center gap-3 rounded-xl px-3 py-3 text-left text-sm"
    : "flex shrink-0 items-center gap-2 rounded-full px-3 py-2 text-xs";
  return `
    <button class="${base} ${selected ? "bg-primary text-on-primary" : "bg-surface-container-low text-on-surface-variant"}" data-action="settings-tab" data-settings-tab="${tab.key}">
      <span class="material-symbols-outlined text-[17px]">${tab.icon}</span>
      <span>${tab.label}</span>
    </button>
  `;
}

function renderSettingsTabContent(active, context) {
  switch (active) {
    case "security":
      return renderSecuritySettings({ state: context.state });
    case "network":
      return renderNetworkSettings(context);
    case "tokens":
      return renderTokenSettings(context);
    case "backup":
      return renderBackupSettings(context);
    case "about":
      return renderAboutSettings();
    case "general":
    default:
      return renderGeneralSettings(context);
  }
}

function renderGeneralSettings({ idleTimeoutOptions, state }) {
  const idleOptions = idleTimeoutOptions.map((option) => `
    <option value="${option.value}" ${Number(state.idleTimeoutMinutes) === option.value ? "selected" : ""}>${option.label}</option>
  `).join("");
  return `
    <section class="settings-fade space-y-3">
      <div class="rounded-[1rem] bg-surface-container-low p-4">
        <label class="block text-[11px] font-semibold uppercase tracking-wider text-on-surface-variant" for="idle-timeout-select">Idle timeout</label>
        <select id="idle-timeout-select" class="mt-2 w-full rounded-lg border border-[#333333] bg-surface-container px-3 py-2 text-sm text-on-surface outline-none">
          ${idleOptions}
        </select>
      </div>
      <div class="rounded-[1rem] bg-surface-container-low p-4">
        <label class="block text-[11px] font-semibold uppercase tracking-wider text-on-surface-variant" for="fiat-currency-select">Fiat currency</label>
        <select id="fiat-currency-select" class="mt-2 w-full rounded-lg border border-[#333333] bg-surface-container px-3 py-2 text-sm text-on-surface outline-none">
          <option value="USD" selected>USD</option>
          <option value="EUR">EUR</option>
          <option value="GBP">GBP</option>
        </select>
      </div>
      <div class="rounded-[1rem] bg-surface-container-low p-4">
        <label class="block text-[11px] font-semibold uppercase tracking-wider text-on-surface-variant" for="language-select">Language</label>
        <select id="language-select" class="mt-2 w-full rounded-lg border border-[#333333] bg-surface-container px-3 py-2 text-sm text-on-surface outline-none">
          <option selected>English</option>
        </select>
      </div>
    </section>
  `;
}

function renderNetworkSettings({ escapeHtml, privateInputAttributes, state }) {
  return `
    <section class="settings-fade space-y-3">
      <div class="rounded-[1rem] bg-surface-container-low p-4">
        <div class="text-[11px] font-semibold uppercase tracking-wider text-on-surface-variant">Custom RPC endpoints</div>
        <div class="mt-3 space-y-2">
          ${["btcRpcUrl", "ethRpcUrl", "solRpcUrl", "ltcRpcUrl"].map((key) => `
            <input class="w-full rounded-lg border border-[#333333] bg-surface-container px-3 py-2 text-xs text-on-surface outline-none" data-rpc-setting="${key}" placeholder="${key.replace("RpcUrl", "").toUpperCase()} RPC URL" value="${escapeHtml(state.customRpc[key] || "")}" ${privateInputAttributes} />
          `).join("")}
        </div>
        <button class="mt-3 rounded-full bg-surface-container-highest px-3 py-2 text-[10px] font-semibold uppercase text-on-surface" data-action="reset-rpc-settings">Reset</button>
      </div>
      <div class="rounded-[1rem] bg-surface-container-low p-4">
        <div class="text-[11px] font-semibold uppercase tracking-wider text-on-surface-variant">SOCKS5 / Tor proxy</div>
        <input id="socks5-proxy-input" class="mt-3 w-full rounded-lg border border-[#333333] bg-surface-container px-3 py-2 text-xs text-on-surface outline-none" placeholder="socks5://127.0.0.1:9050" value="${escapeHtml(state.socks5ProxyUrl)}" ${privateInputAttributes} />
        <button class="mt-3 rounded-full bg-surface-container-highest px-3 py-2 text-[10px] font-semibold uppercase text-on-surface" data-action="test-proxy-connection">Test Connection</button>
      </div>
    </section>
  `;
}

function renderTokenSettings({ escapeHtml, getAllTokens, getConfiguredTokens, privateInputAttributes, renderAssetLogo, state }) {
  const configMap = new Map(getConfiguredTokens().map((token) => [token.symbol, token]));
  const tokens = getAllTokens().map((token) => ({
    ...token,
    enabled: configMap.get(token.symbol)?.enabled ?? false,
  })).sort((left, right) => {
    if (left.enabled !== right.enabled) return left.enabled ? -1 : 1;
    return left.name.localeCompare(right.name);
  });
  return `
    <section class="settings-fade space-y-3">
      <div class="rounded-[1rem] bg-surface-container-low p-4">
        <div class="text-[11px] font-semibold uppercase tracking-wider text-on-surface-variant">Add custom token</div>
        <div class="mt-3 flex gap-2">
          <input id="custom-token-address-input" class="min-w-0 flex-1 rounded-xl border border-outline-variant bg-surface-container-highest px-3 py-2 text-xs text-on-surface outline-none" placeholder="ERC-20 contract or SPL mint" value="${escapeHtml(state.customTokenAddress)}" ${privateInputAttributes} />
          <button class="rounded-full bg-primary px-3 py-2 text-[10px] font-semibold uppercase text-on-primary" data-action="add-custom-token">Add</button>
        </div>
      </div>
      <div class="space-y-2">
        ${tokens.map((token) => `
          <button class="flex w-full items-center justify-between rounded-[1rem] bg-surface-container-low px-3 py-3 text-left" data-token-symbol="${escapeHtml(token.symbol)}">
            <div class="flex min-w-0 items-center gap-3">
              ${renderAssetLogo(token.symbol.toLowerCase(), 28)}
              <div class="min-w-0">
                <div class="truncate text-sm font-semibold text-on-surface">${escapeHtml(token.name)}</div>
                <div class="text-[11px] text-on-surface-variant">${escapeHtml(token.symbol)}</div>
              </div>
            </div>
            <div class="h-6 w-11 shrink-0 rounded-full ${token.enabled ? "bg-primary" : "bg-[#333333]"} p-1 transition-colors">
              <div class="h-4 w-4 rounded-full bg-white transition-transform ${token.enabled ? "translate-x-5" : "translate-x-0"}"></div>
            </div>
          </button>
        `).join("")}
      </div>
    </section>
  `;
}

function renderBackupSettings({ escapeHtml, state }) {
  return `
    <section class="settings-fade space-y-3">
      <div class="rounded-[1rem] bg-surface-container-low p-4">
        <div class="text-[11px] font-semibold uppercase tracking-wider text-on-surface-variant">VAULTED2 backup</div>
        <button class="mt-3 rounded-full bg-surface-container-highest px-3 py-2 text-[10px] font-semibold uppercase text-on-surface" data-action="download-backup">Export encrypted backup</button>
        <button class="ml-2 mt-3 rounded-full bg-surface-container-highest px-3 py-2 text-[10px] font-semibold uppercase text-on-surface" data-action="restore-mode-backup">Import backup</button>
      </div>
      <div class="rounded-[1rem] bg-surface-container-low p-4">
        <div class="text-[11px] font-semibold uppercase tracking-wider text-on-surface-variant">SLIP-39 Shamir shares</div>
        <div class="mt-3 grid grid-cols-2 gap-2">
          <input id="shamir-threshold-input" class="rounded-lg border border-[#333333] bg-surface-container px-3 py-2 text-xs text-on-surface outline-none" type="number" min="2" max="16" value="${state.shamirThreshold}" />
          <input id="shamir-total-input" class="rounded-lg border border-[#333333] bg-surface-container px-3 py-2 text-xs text-on-surface outline-none" type="number" min="2" max="16" value="${state.shamirTotalShares}" />
        </div>
        <div class="mt-2 text-[11px] leading-5 text-error">You need threshold shares to recover. Store separately.</div>
        <button class="mt-3 inline-flex items-center gap-2 rounded-full bg-surface-container-highest px-3 py-2 text-[10px] font-semibold uppercase text-on-surface" data-action="generate-shamir-shares">
          ${state.loadingMessage === "Verifying..." ? `<span class="settings-spinner"></span>` : ""}
          <span>${state.loadingMessage === "Verifying..." ? "Verifying..." : "Generate Shares"}</span>
        </button>
        ${state.shamirShares.length ? `<div class="mt-3 space-y-2">${state.shamirShares.map((share, index) => `
          <button class="w-full rounded-lg bg-surface-container px-3 py-2 text-left font-mono text-[10px] text-on-surface" data-action="copy-shamir-share" data-share-index="${index}">${escapeHtml(share)}</button>
        `).join("")}</div>` : ""}
      </div>
    </section>
  `;
}

function renderAboutSettings() {
  return `
    <section class="settings-fade space-y-3">
      <div class="rounded-[1rem] bg-surface-container-low p-4 text-sm text-on-surface">
        <div class="text-[11px] font-semibold uppercase tracking-wider text-on-surface-variant">Version</div>
        <div class="mt-2">Vaulted 0.1.0</div>
      </div>
      <div class="rounded-[1rem] bg-surface-container-low p-4 text-sm text-on-surface">
        <div class="text-[11px] font-semibold uppercase tracking-wider text-on-surface-variant">Privacy</div>
        <div class="mt-2 text-on-surface-variant">No telemetry, no analytics, no hosted wallet account.</div>
      </div>
      <div class="rounded-[1rem] bg-surface-container-low p-4 text-sm text-on-surface">
        <div class="text-[11px] font-semibold uppercase tracking-wider text-on-surface-variant">CSP allowlist</div>
        <div class="mt-2 text-on-surface-variant">Configured wallet RPC, price, swap, and block explorer endpoints only.</div>
      </div>
      <div class="rounded-[1rem] bg-surface-container-low p-4 text-sm text-on-surface">
        <div class="text-[11px] font-semibold uppercase tracking-wider text-on-surface-variant">Open source</div>
        <div class="mt-2 text-on-surface-variant">Repository links are managed by the packaged desktop shell.</div>
      </div>
    </section>
  `;
}

export function renderManageTokensScreen(context) {
  return renderSettingsPanel({ ...context, state: { ...context.state, settingsTab: "tokens" } });
}

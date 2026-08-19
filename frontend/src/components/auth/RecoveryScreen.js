export function renderRecoveryScreen({
  ephemeralSecrets,
  escapeHtml,
  renderBackButton,
  sensitiveBlurClass,
  state,
}) {
  const words = ephemeralSecrets.recoveryMnemonic ? ephemeralSecrets.recoveryMnemonic.split(/\s+/).filter(Boolean) : [];
  const visibleWords = words.length > 0 ? words : Array(24).fill("unavailable");
  const columns = [visibleWords.slice(0, 8), visibleWords.slice(8, 16), visibleWords.slice(16, 24)];
  const blurClass = sensitiveBlurClass();
  const columnMarkup = columns
    .map((column, columnIndex) => {
      const startIndex = columnIndex * 8;
      const rows = column
        .map(
          (word, rowIndex) => `
            <div class="flex items-center gap-2 py-1">
              <span class="w-5 font-mono text-[10px] text-on-surface-variant">${String(startIndex + rowIndex + 1).padStart(2, "0")}</span>
              <span class="min-w-0 font-mono text-[0.84rem] text-on-surface">${escapeHtml(word)}</span>
            </div>
          `
        )
        .join("");
      return `<div class="min-w-0 ${blurClass}">${rows}</div>`;
    })
    .join("");

  return `
    <main class="relative mx-auto flex h-screen w-full max-w-[380px] flex-col overflow-hidden px-4 pb-5 pt-6">
      ${renderBackButton()}
      <div class="mb-6 shrink-0 flex items-center justify-center gap-2">
        <div class="h-[3px] w-[60px] rounded-full bg-primary"></div>
        <div class="h-[3px] w-[60px] rounded-full bg-primary"></div>
        <div class="h-[3px] w-[60px] rounded-full bg-[#333333]"></div>
      </div>
      <section class="shrink-0 text-center">
        <h2 class="font-headline text-lg font-medium tracking-tight text-on-background">Recovery Phrase</h2>
        <p class="mt-1 text-[0.76rem] text-on-surface-variant">Write these words down offline</p>
      </section>
      <div class="min-h-0 flex-1 overflow-y-auto pr-1 [scrollbar-width:none] [-ms-overflow-style:none]">
        <div class="mt-4 rounded-[1rem] border border-red-500/30 bg-red-500/10 px-4 py-3 text-center">
          <div class="text-[11px] font-semibold uppercase tracking-[0.18em] text-red-300">Critical</div>
          <div class="mt-2 text-[12px] leading-5 text-red-200">
            This recovery key is shown only once during creation. If you leave this screen without backing it up, Vaulted will never show it again.
          </div>
        </div>
        ${!state.screenshotProtection ? `
          <div class="streamproof-panel mt-4 rounded-[1rem] px-4 py-3 text-center">
            <div class="text-[11px] font-semibold uppercase tracking-[0.2em] text-primary">Streamproof fallback</div>
            <div class="mt-2 text-xs leading-5 text-on-surface-variant">Window capture protection is off, so the recovery phrase is blurred inside the app.</div>
            <button class="mt-3 rounded-full bg-surface-container-highest px-4 py-2 text-[11px] font-semibold uppercase tracking-wide text-on-surface active:scale-[0.98]" data-action="toggle-reveal-sensitive">
              ${state.revealSensitive ? "Hide Phrase" : "Reveal Phrase"}
            </button>
          </div>
        ` : ""}
        <div class="mx-auto grid grid-cols-3 gap-3 py-6" data-recovery-phrase>
          ${columnMarkup}
        </div>
        <div class="pb-4 text-center text-[0.72rem] text-on-surface-variant">
          Store this phrase offline. Never save it in screenshots, cloud drives, or chat apps.
        </div>
      </div>
      <footer class="shrink-0 pt-3">
        <button class="glass-card button-compact mb-3 w-full font-headline font-medium uppercase tracking-[0.12em] text-on-surface active:scale-[0.98]" data-action="copy-recovery-phrase">
          Copy Phrase
        </button>
        <button class="glass-card button-compact mb-3 w-full font-headline font-medium uppercase tracking-[0.12em] text-on-surface active:scale-[0.98]" data-action="download-backup">
          Download Encrypted Backup
        </button>
        <button class="liquid-primary-button button-compact w-full font-headline font-medium uppercase tracking-[0.12em] text-on-primary-container transition-all duration-300 active:scale-[0.98]" data-action="continue-from-recovery">
          I Have Backed Up My Phrase
        </button>
      </footer>
    </main>
  `;
}

export function renderRestoreScreen({
  escapeHtml,
  privateInputAttributes,
  state,
}) {
  const isPhraseMode = state.restoreFlow === "phrase";
  const inputs = Array.from({ length: 24 }, (_, index) => `
      <div class="relative">
        <span class="absolute left-3 top-1/2 -translate-y-1/2 text-[9px] font-semibold text-on-surface-variant/70">${String(index + 1).padStart(2, "0")}</span>
      <input id="word-${index + 1}" class="restore-entry-field w-full rounded-xl border border-outline-variant bg-surface-container-highest py-2 pl-8 pr-3 text-[12px] font-medium text-on-surface placeholder:text-on-surface-variant/75 focus:border-primary/60" placeholder="word" data-word-index="${index}" ${privateInputAttributes} />
    </div>
  `).join("");

  return `
    <main class="relative mx-auto flex h-screen w-full max-w-[380px] flex-col px-4 pb-6 pt-6">
      <div class="flex items-center gap-3 px-1 py-2">
        <button class="flex h-9 w-9 items-center justify-center text-primary active:scale-95" data-action="back">
          <span class="material-symbols-outlined text-[1.35rem]">arrow_back</span>
        </button>
        <span class="font-headline text-[18px] font-semibold text-on-surface">Restore Access</span>
      </div>
      <div class="mb-4 mt-2 flex items-center rounded-xl bg-surface-container-low p-1">
        <button class="flex-1 rounded-lg py-1.5 text-[10px] font-label uppercase tracking-widest ${isPhraseMode ? "bg-surface-container-highest text-on-surface shadow-sm" : "text-on-surface-variant"}" data-action="restore-mode-phrase">Enter Phrase</button>
        <button class="flex-1 rounded-lg py-1.5 text-[10px] font-label uppercase tracking-widest ${!isPhraseMode ? "bg-surface-container-highest text-on-surface shadow-sm" : "text-on-surface-variant"}" data-action="restore-mode-backup">Import Backup File</button>
      </div>
      ${isPhraseMode ? `
        <div class="mb-4 grid flex-1 grid-cols-3 gap-2 content-start">${inputs}</div>
        <details class="mb-4 rounded-xl border border-outline-variant/40 bg-surface-container-low px-3 py-2">
          <summary class="cursor-pointer text-[11px] font-semibold uppercase tracking-wider text-on-surface-variant">Advanced - BIP39 passphrase</summary>
          <input id="restore-passphrase-input" class="mt-3 w-full rounded-xl border border-outline-variant bg-surface-container-highest px-3 py-2 text-sm text-on-surface outline-none focus:border-primary/60" type="password" placeholder="Optional passphrase" value="${escapeHtml(state.restorePassphrase)}" ${privateInputAttributes} />
          <div class="mt-2 text-[11px] leading-5 text-error">Lose this passphrase = lose the wallet, even with the seed.</div>
        </details>
        <button id="restore-wallet-btn" class="w-full rounded-full bg-gradient-to-br from-primary to-primary-container px-6 py-3 font-headline text-sm font-extrabold tracking-wide text-on-primary-container shadow-lg shadow-primary/20 transition-all active:scale-[0.98]">
          Import Wallet
        </button>
      ` : `
        <div class="mb-4 flex flex-1 flex-col rounded-[1.5rem] bg-surface-container-low p-4">
          <div class="font-headline text-sm font-bold text-on-surface">Import Encrypted Backup</div>
          <button class="mt-4 w-fit rounded-full bg-surface-container-highest px-4 py-2 text-sm font-semibold text-on-surface active:scale-95" data-action="browse-backup-file">
            Browse Files
          </button>
          <div class="mt-3 text-xs text-on-surface-variant">${escapeHtml(state.restoreBackupPath || "No file selected")}</div>
          <label class="mt-5 text-[11px] font-semibold uppercase tracking-wider text-on-surface-variant">PIN</label>
          <input id="backup-pin-input" class="restore-entry-field mt-2 w-full rounded-xl border border-outline-variant bg-surface-container-highest py-3 px-4 text-sm font-medium text-on-surface placeholder:text-on-surface-variant/75 focus:border-primary/60" type="password" placeholder="Enter PIN" ${privateInputAttributes} />
          <details class="mt-4 rounded-xl border border-outline-variant/40 bg-surface-container px-3 py-2">
            <summary class="cursor-pointer text-[11px] font-semibold uppercase tracking-wider text-on-surface-variant">Advanced - BIP39 passphrase</summary>
            <input id="backup-passphrase-input" class="mt-3 w-full rounded-xl border border-outline-variant bg-surface-container-highest px-3 py-2 text-sm text-on-surface outline-none focus:border-primary/60" type="password" placeholder="Optional passphrase" value="${escapeHtml(state.restorePassphrase)}" ${privateInputAttributes} />
            <div class="mt-2 text-[11px] leading-5 text-error">Lose this passphrase = lose the wallet, even with the seed.</div>
          </details>
          ${state.loading ? `<div class="mt-3 text-xs text-on-surface-variant">Decrypting backup...</div>` : ""}
        </div>
        <button id="restore-backup-btn" class="w-full rounded-full px-6 py-3 font-headline text-sm font-extrabold tracking-wide text-on-primary-container shadow-lg shadow-primary/20 transition-all active:scale-[0.98] bg-[#333333] opacity-50 cursor-not-allowed" data-action="restore-from-backup" disabled>
          ${state.loading ? "Decrypting backup..." : "Restore Wallet"}
        </button>
      `}
    </main>
  `;
}

export function renderAddressBook({ escapeHtml, state }) {
  return `
    <main class="relative mx-auto flex h-screen w-full max-w-[380px] flex-col px-4 pb-6 pt-7">
      <div class="flex items-center gap-3 px-1 py-2">
        <button class="flex h-9 w-9 items-center justify-center text-primary active:scale-95" data-action="back">
          <span class="material-symbols-outlined text-[1.35rem]">arrow_back</span>
        </button>
        <span class="font-headline text-[18px] font-semibold text-on-surface">Address Book</span>
      </div>
      <div class="mt-4 space-y-2">
        ${state.addressBook.length ? state.addressBook.map((entry) => `
          <div class="rounded-[1rem] bg-surface-container-low px-3 py-3">
            <div class="flex items-center justify-between gap-3">
              <div>
                <div class="text-sm font-semibold text-on-surface">${escapeHtml(entry.label)}</div>
                <div class="text-[11px] text-on-surface-variant">${escapeHtml(entry.symbol)}</div>
              </div>
              <button class="text-[10px] uppercase text-error" data-action="delete-address-book-entry" data-address="${escapeHtml(entry.address)}">Delete</button>
            </div>
            <div class="mt-2 break-all font-mono text-[11px] text-on-surface-variant">${escapeHtml(entry.address)}</div>
          </div>
        `).join("") : `<div class="mt-20 text-center text-sm text-on-surface-variant">No saved addresses</div>`}
      </div>
    </main>
  `;
}

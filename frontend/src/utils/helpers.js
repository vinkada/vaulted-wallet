export function escapeHtml(value) {
  return String(value ?? "").replace(/[&<>"']/g, (char) => {
    const map = {
      "&": "&amp;",
      "<": "&lt;",
      ">": "&gt;",
      '"': "&quot;",
      "'": "&#39;",
    };
    return map[char];
  });
}

export function formatCompactAddress(address) {
  if (!address) {
    return "";
  }
  return address.length <= 14 ? address : `${address.slice(0, 6)}...${address.slice(-4)}`;
}

export function trimTrailingZerosDecimal(value) {
  const raw = String(value ?? "").trim();
  if (!raw.includes(".")) {
    return raw;
  }
  return raw.replace(/(\.\d*?[1-9])0+$/, "$1").replace(/\.0+$/, "").replace(/\.$/, "");
}

export function formatUsd(value) {
  return new Intl.NumberFormat("en-US", {
    style: "currency",
    currency: "USD",
    minimumFractionDigits: 2,
    maximumFractionDigits: 2,
  }).format(Number(value ?? 0));
}

export function normalizeTimestamp(timestamp) {
  const numeric = Number(timestamp || 0);
  if (!Number.isFinite(numeric) || numeric <= 0) {
    return Date.now();
  }
  return numeric < 1_000_000_000_000 ? numeric * 1000 : numeric;
}

export async function copyWithAutoClear({ text, label = "Copied", onCopied, onCleared, delayMs = 60_000 }) {
  await navigator.clipboard.writeText(text);
  if (typeof onCopied === "function") {
    onCopied(`${label} copied. Clipboard clears in 60 seconds.`);
  }
  const timer = window.setTimeout(async () => {
    try {
      const current = await navigator.clipboard.readText();
      if (current === text) {
        await navigator.clipboard.writeText("");
      }
    } catch (_) {
      // Clipboard permissions can change after the copy; clearing is best-effort.
    }
    if (typeof onCleared === "function") {
      onCleared();
    }
  }, delayMs);
  return timer;
}

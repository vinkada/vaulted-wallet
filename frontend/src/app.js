import { invoke, listen } from "./utils/tauri.js";
import {
  copyWithAutoClear as helperCopyWithAutoClear,
  escapeHtml as helperEscapeHtml,
  formatCompactAddress as helperFormatCompactAddress,
  formatUsd as helperFormatUsd,
  normalizeTimestamp as helperNormalizeTimestamp,
  trimTrailingZerosDecimal as helperTrimTrailingZerosDecimal,
} from "./utils/helpers.js";
import {
  ALL_TOKENS,
  CLIPBOARD_AUTO_CLEAR_MS,
  DEFAULT_TOKEN_ORDER,
  IDLE_CHECK_MS,
  IDLE_TIMEOUT_OPTIONS,
  PRICE_CACHE_TTL,
  TRANSFER_SUPPORTED_SYMBOLS,
  createInitialMarketData,
  ephemeralSecrets,
  getDefaultTokenConfig,
  screens,
  state,
} from "./state.js";
import { renderPinScreen, renderStartup as renderStartupScreen } from "./components/auth/PinScreen.js";
import { renderRecoveryScreen, renderRestoreScreen } from "./components/auth/RecoveryScreen.js";
import { renderReceiveScreen } from "./components/receive/ReceiveScreen.js";
import { renderTxDetail } from "./components/transactions/TxDetail.js";
import { renderTxHistory } from "./components/transactions/TxHistory.js";
import { renderAddressBook as renderAddressBookComponent } from "./components/wallet/AddressBook.js";
import {
  renderAssetCard as renderAssetCardComponent,
  renderAssetDetailScreen,
  renderDashboardScreen,
} from "./components/wallet/WalletDetail.js";
import { renderWalletList } from "./components/wallet/WalletList.js";
import { renderSendForm as renderSendFormComponent, renderSendSelect as renderSendSelectComponent } from "./components/send/SendForm.js";
import { renderSendReview as renderSendReviewComponent, renderSendSuccess as renderSendSuccessComponent } from "./components/send/SendReview.js";
import { renderSwapScreen } from "./components/swap/SwapScreen.js";
import {
  renderSettingsPanel,
  renderManageTokensScreen,
} from "./components/settings/SettingsPanel.js";
import {
  renderBottomNav as renderBottomNavComponent,
  renderDragRegion as renderDragRegionComponent,
  renderStatus as renderStatusComponent,
  renderToast as renderToastComponent,
} from "./components/tray/TrayWindow.js";
import "./style.css";

let clipboardAutoClearTimer = null;
let clipboardToastTimer = null;
let lastInteractionAt = Date.now();
let lastInteractionUpdateAt = 0;

const app = document.querySelector("#app");
const dropdownOverlay = document.querySelector("#dropdown-overlay");

function escapeHtml(value) {
  return helperEscapeHtml(value);
}

const qrSvgCache = new Map();
const qrSvgPending = new Map();

async function ensureQrSvg(data) {
  if (!data) {
    return "";
  }
  if (qrSvgCache.has(data)) {
    return qrSvgCache.get(data);
  }
  let pending = qrSvgPending.get(data);
  if (!pending) {
    pending = invoke("generate_qr_svg", { data })
      .then((svg) => {
        qrSvgCache.set(data, svg);
        qrSvgPending.delete(data);
        return svg;
      })
      .catch((err) => {
        qrSvgPending.delete(data);
        throw err;
      });
    qrSvgPending.set(data, pending);
  }
  return pending;
}

function fillQrPlaceholders(root) {
  const targets = (root || document).querySelectorAll("[data-qr-data]:not([data-qr-rendered='true'])");
  targets.forEach((node) => {
    const data = node.getAttribute("data-qr-data");
    if (!data) {
      return;
    }
    const cached = qrSvgCache.get(data);
    if (cached) {
      node.innerHTML = cached;
      node.setAttribute("data-qr-rendered", "true");
      return;
    }
    ensureQrSvg(data)
      .then((svg) => {
        if (!node.isConnected) {
          return;
        }
        if (node.getAttribute("data-qr-data") !== data) {
          return;
        }
        node.innerHTML = svg;
        node.setAttribute("data-qr-rendered", "true");
      })
      .catch(() => {
        // leave placeholder; render() will retry on next paint
      });
  });
}

function getPinStrength(pin) {
  const value = String(pin ?? "");
  const hasLower = /[a-z]/.test(value);
  const hasUpper = /[A-Z]/.test(value);
  const hasDigit = /\d/.test(value);
  const hasSpecial = /[^A-Za-z0-9]/.test(value);
  const score = Math.min(value.length * 10, 40)
    + (hasUpper ? 15 : 0)
    + (hasLower ? 10 : 0)
    + (hasDigit ? 15 : 0)
    + (hasSpecial ? 20 : 0);
  const percentage = Math.min(score, 100);

  let label = "Weak";
  let labelClass = "text-on-surface-variant";
  if (percentage > 75) {
    label = "Strong";
    labelClass = "text-primary";
  } else if (percentage > 50) {
    label = "Good";
  } else if (percentage > 25) {
    label = "Fair";
  }

  return { percentage, label, labelClass };
}

function wordsForRestore() {
  return Array.from({ length: state.restoreWordCount }, (_, index) => {
    const input = document.getElementById(`word-${index + 1}`);
    return input?.value?.trim().toLowerCase() || "";
  });
}

function getRestoreMnemonic() {
  if (ephemeralSecrets.restoreMnemonic.trim()) {
    return ephemeralSecrets.restoreMnemonic.trim();
  }
  return wordsForRestore()
    .map((word) => word.trim())
    .filter(Boolean)
    .join(" ");
}

function clearSensitiveDomInputs() {
  const selectors = [
    "#pin-password-input",
    "#lock-pin-input",
    "#backup-pin-input",
    "#create-passphrase-input",
    "#restore-passphrase-input",
    "#backup-passphrase-input",
    "#verify-password-input",
    "[data-word-index]",
  ];
  selectors.forEach((selector) => {
    document.querySelectorAll(selector).forEach((element) => {
      if ("value" in element) {
        element.value = "";
      }
    });
  });
}

function clearRestorePhraseState() {
  ephemeralSecrets.restoreMnemonic = "";
  state.pendingRestoreWalletName = null;
  state.restoreFlow = "phrase";
  state.restoreMode = "phrase";
  state.restoreWordCount = 12;
  state.restorePassphrase = "";
}

function clearBackupRestoreState() {
  state.restoreBackupPath = "";
}

function clearRecoveryPhraseState() {
  ephemeralSecrets.recoveryMnemonic = "";
  state.info = "";
}

function clearPassphraseState() {
  state.createPassphrase = "";
  state.restorePassphrase = "";
}

function clearAllFrontendSecrets() {
  clearRestorePhraseState();
  clearBackupRestoreState();
  clearRecoveryPhraseState();
  clearPassphraseState();
  state.createBtcAddressType = "segwit";
  clearSensitiveDomInputs();
}

function clearRuntimeCaches() {
  state.marketData = createInitialMarketData();
  state.chartCursor = null;
  state.chartCache = {};
  state.chartRequests = {};
  state.priceCache = { data: null, timestamp: 0, promise: null };
  state.prices = {};
}

async function clearWebviewStorage() {
  try {
    window.localStorage.clear();
  } catch {}

  try {
    window.sessionStorage.clear();
  } catch {}

  if (typeof window.caches !== "undefined") {
    try {
      const keys = await window.caches.keys();
      await Promise.all(keys.map((key) => window.caches.delete(key)));
    } catch {}
  }

  if (typeof window.indexedDB !== "undefined" && typeof window.indexedDB.databases === "function") {
    try {
      const databases = await window.indexedDB.databases();
      await Promise.all(
        databases
          .map((entry) => entry?.name)
          .filter(Boolean)
          .map((name) => new Promise((resolve) => {
            const request = window.indexedDB.deleteDatabase(name);
            request.onsuccess = () => resolve();
            request.onerror = () => resolve();
            request.onblocked = () => resolve();
          }))
      );
    } catch {}
  }
}

async function purgeWebviewState() {
  clearRuntimeCaches();
  await clearWebviewStorage();
}

function getAssetBalance(asset) {
    const normalized = String(asset || "").toUpperCase();
    return Number(state.balances?.[normalized] ?? 0);
}

function getAssetDecimals(asset) {
  switch (String(asset || "").toUpperCase()) {
    case "SOL":
      return 9;
    case "ETH":
      return 18;
    case "BTC":
    case "LTC":
      return 8;
    case "USDT":
    case "USDC":
      return 6;
    default:
      return 8;
  }
}

function formatTokenAmount(value, { asset, minDecimals = 2 } = {}) {
  const numericValue = Number(value ?? 0);
  if (!Number.isFinite(numericValue) || numericValue === 0) {
    return Number(0).toFixed(minDecimals);
  }

  const maxDecimals = Math.min(getAssetDecimals(asset), 9);
  let fractionDigits = minDecimals;
  if (Math.abs(numericValue) < 1) {
    fractionDigits = maxDecimals;
  } else if (Math.abs(numericValue) < 100) {
    fractionDigits = Math.min(Math.max(minDecimals, 4), maxDecimals);
  }

  const formatted = numericValue.toLocaleString("en-US", {
    minimumFractionDigits: minDecimals,
    maximumFractionDigits: fractionDigits,
    useGrouping: false,
  });

  if (!formatted.includes(".")) {
    return formatted;
  }

  const [whole, fractional] = formatted.split(".");
  const trimmedFractional = fractional.replace(/0+$/, "");
  if (!trimmedFractional) {
    return `${whole}.${"0".repeat(minDecimals)}`;
  }
  return `${whole}.${trimmedFractional.padEnd(minDecimals, "0")}`;
}

function decimalToScaledBigInt(value, decimals) {
  const raw = String(value ?? "").trim();
  if (!raw) {
    return 0n;
  }

  const normalized = raw.replace(",", ".");
  if (!/^\d+(\.\d+)?$/.test(normalized)) {
    return null;
  }

  const [wholePart, fractionalPart = ""] = normalized.split(".");
  const paddedFractional = `${fractionalPart}${"0".repeat(decimals)}`.slice(0, decimals);
  return BigInt(wholePart) * 10n ** BigInt(decimals) + BigInt(paddedFractional || "0");
}

function scaledBigIntToDecimalString(value, decimals) {
  const numeric = BigInt(value ?? 0);
  const scale = 10n ** BigInt(decimals);
  const whole = numeric / scale;
  const fractional = (numeric % scale).toString().padStart(decimals, "0").replace(/0+$/, "");
  return fractional ? `${whole}.${fractional}` : whole.toString();
}

function getCachedSendLimit(symbol) {
  return state.sendLimits[String(symbol || "").toUpperCase()] || null;
}

async function refreshSendLimits(symbol) {
  const upperSymbol = String(symbol || "").toUpperCase();
  if (!state.pin || !upperSymbol) {
    delete state.sendLimits[upperSymbol];
    return null;
  }

  try {
    const feeParams = getSelectedFeeInvokeParams(upperSymbol);
    const limits = await invoke("get_send_limits", { password: state.pin, symbol: upperSymbol, ...feeParams });
    state.sendLimits[upperSymbol] = limits;
    return limits;
  } catch {
    delete state.sendLimits[upperSymbol];
    return null;
  }
}

function getSendableBalance(symbol) {
  const upperSymbol = String(symbol || "").toUpperCase();
  const limits = getCachedSendLimit(upperSymbol);
  if (limits?.maxSpendableSmallest) {
    return Number(scaledBigIntToDecimalString(BigInt(limits.maxSpendableSmallest), Number(limits.decimals || getAssetDecimals(upperSymbol))));
  }
  return getAssetBalance(upperSymbol);
}

function formatAssetBalance(asset) {
  return `${formatTokenAmount(getAssetBalance(asset), { asset })} ${asset}`;
}

function maskedValue(value = "••••••") {
  return state.hideBalances ? "••••••" : value;
}

function shouldBlurSensitiveElements() {
  return !state.screenshotProtection && !state.revealSensitive;
}

function sensitiveBlurClass() {
  return shouldBlurSensitiveElements() ? "streamproof-blur" : "";
}

function getEffectiveWindowProtection(screen = state.screen) {
  void screen;
  return state.screenshotProtection;
}

async function syncScreenProtection(screen = state.screen) {
  await invoke("set_screen_protection", {
    protected: getEffectiveWindowProtection(screen),
    sessionToken: state.sessionToken || null,
  }).catch(() => {});
}

function getFeeFamily(symbol) {
  const upperSymbol = String(symbol || "").toUpperCase();
  if (upperSymbol === "USDT" || upperSymbol === "USDC") return "ETH";
  if (upperSymbol === "BTC") return "BTC";
  if (upperSymbol === "ETH") return "ETH";
  if (upperSymbol === "SOL") return "SOL";
  return "";
}

function gweiToWeiString(value) {
  const scaled = decimalToScaledBigInt(value, 9);
  return scaled === null ? "" : scaled.toString();
}

function weiToGweiLabel(value) {
  const wei = BigInt(String(value || "0"));
  return trimTrailingZerosDecimal(scaledBigIntToDecimalString(wei, 9));
}

function getSelectedFeeInvokeParams(symbol) {
  const family = getFeeFamily(symbol);
  if (family === "BTC") {
    const rate = getSelectedBtcFeeRate();
    return rate ? { feeRateSatPerVb: rate } : {};
  }
  if (family === "ETH") {
    const fee = getSelectedEthFee();
    return fee ? { maxPriorityFeePerGas: fee.tip, maxFeePerGas: fee.cap, ethMaxFeePerGas: fee.cap } : {};
  }
  if (family === "SOL") {
    const price = getSelectedSolPriorityFee();
    return { computeUnitPriceMicrolamports: price, solComputeUnitPriceMicrolamports: price };
  }
  return {};
}

function getSelectedBtcFeeRate() {
  const pref = state.feePreferences.BTC;
  if (pref.tier === "custom") {
    return Math.max(1, Math.floor(Number(pref.customSatPerVb || 0)));
  }
  return Number(state.feeTiers.BTC?.[pref.tier] || 0);
}

function getSelectedEthFee() {
  const pref = state.feePreferences.ETH;
  if (pref.tier === "custom") {
    const tip = gweiToWeiString(pref.customTipGwei);
    const cap = gweiToWeiString(pref.customCapGwei);
    return tip && cap ? { tip, cap } : null;
  }
  return state.feeTiers.ETH?.[pref.tier] || null;
}

function getSelectedSolPriorityFee() {
  const pref = state.feePreferences.SOL;
  if (pref.tier === "custom") {
    return Math.max(0, Math.floor(Number(pref.customMicrolamports || 0)));
  }
  return Number(state.feeTiers.SOL?.[pref.tier] || 0);
}

async function ensureFeeTiers(symbol) {
  const family = getFeeFamily(symbol);
  if (!family || state.feeTiers[family]) {
    return;
  }
  try {
    if (family === "BTC") {
      state.feeTiers.BTC = await invoke("get_btc_fee_tiers", { password: state.pin });
    } else if (family === "ETH") {
      state.feeTiers.ETH = await invoke("get_eth_fee_tiers", { password: state.pin });
    } else if (family === "SOL") {
      state.feeTiers.SOL = await invoke("get_sol_priority_fee_tiers", { password: state.pin });
    }
  } catch {
    state.feeTiers[family] = null;
  }
}

function isAuthenticatedScreen(screen = state.screen) {
  return Boolean(state.pin && !state.isLocked && state.walletInfo)
    && ![screens.startup, screens.pin, screens.recovery, screens.restore].includes(screen);
}

function markUserInteraction() {
  const now = Date.now();
  if (now - lastInteractionUpdateAt < 1000) {
    return;
  }
  lastInteractionUpdateAt = now;
  lastInteractionAt = now;
}

async function checkIdleAutoLock() {
  const timeoutMinutes = Number(state.idleTimeoutMinutes || 0);
  if (!timeoutMinutes || !isAuthenticatedScreen()) {
    return;
  }

  if (Date.now() - lastInteractionAt < timeoutMinutes * 60_000) {
    return;
  }

  lastInteractionAt = Date.now();
  await invoke("lock_wallet").catch(() => {
    handleAction("lock-wallet");
  });
}

function formatCompactAddress(address) {
  return helperFormatCompactAddress(String(address ?? ""));
}

function getSelectedSendMeta() {
  return getAssetMeta(state.sendForm.assetKey || "btc");
}

function getEffectiveSendRecipient() {
  return state.resolvedRecipient?.name === state.sendForm.recipient.trim()
    ? state.resolvedRecipient.address
    : state.sendForm.recipient;
}

function getSendUsdValue() {
  const meta = getSelectedSendMeta();
  const price = Number(state.marketData[meta.key]?.price ?? 0);
  const amount = Number(state.sendForm.amount || 0);
  return price * amount;
}

function getSendLimitLabel(symbol) {
  const upperSymbol = String(symbol || "").toUpperCase();
  const spendable = formatTokenAmount(getSendableBalance(upperSymbol), { asset: upperSymbol });
  return `${spendable} ${upperSymbol} spendable`;
}

function renderSendReserveHint(symbol) {
  const upperSymbol = String(symbol || "").toUpperCase();
  const limits = getCachedSendLimit(upperSymbol);
  if (!limits) {
    return "";
  }

  const feeAssetSymbol = String(limits.feeAssetSymbol || upperSymbol).toUpperCase();
  const feeAmount = formatTokenAmount(
    Number(scaledBigIntToDecimalString(BigInt(limits.feeSmallest || "0"), getAssetDecimals(feeAssetSymbol))),
    { asset: feeAssetSymbol, minDecimals: feeAssetSymbol === "ETH" ? 6 : 2 }
  );
  const reserveSmallest = BigInt(limits.reserveSmallest || "0");
  const safeUpperSymbol = escapeHtml(upperSymbol);
  const safeFeeAmount = escapeHtml(feeAmount);

  if (upperSymbol === "SOL") {
    const reserveAmount = formatTokenAmount(
      Number(scaledBigIntToDecimalString(reserveSmallest, getAssetDecimals("SOL"))),
      { asset: "SOL", minDecimals: 6 }
    );
    return `<div class="mt-3 text-[11px] leading-5 text-on-surface-variant">Solana keeps ${escapeHtml(reserveAmount)} SOL plus about ${safeFeeAmount} SOL reserved. That is why the full balance is not always sendable.</div>`;
  }

  if (upperSymbol === "ETH") {
    return `<div class="mt-3 text-[11px] leading-5 text-on-surface-variant">Ethereum network fees are deducted in ETH. About ${safeFeeAmount} ETH is kept for gas.</div>`;
  }

  if (upperSymbol === "USDT" || upperSymbol === "USDC") {
    return `<div class="mt-3 text-[11px] leading-5 text-on-surface-variant">${safeUpperSymbol} transfers need ETH for gas. About ${safeFeeAmount} ETH is required, otherwise sending stays disabled.</div>`;
  }

  if (upperSymbol === "BTC" || upperSymbol === "LTC") {
    return `<div class="mt-3 text-[11px] leading-5 text-on-surface-variant">Network fees are deducted in ${safeUpperSymbol}. About ${safeFeeAmount} ${safeUpperSymbol} is reserved, so the full balance is not spendable.</div>`;
  }

  return "";
}

function isSendScreenValid() {
  const meta = getSelectedSendMeta();
  return isSendFormValid(meta.symbol);
}

function getFiatValueAtSendTime() {
  const value = getSendUsdValue();
  return Number.isFinite(value) && value > 0 ? value.toFixed(2) : "";
}

function needsEthAddressValidation(symbol) {
  return ["ETH", "USDT", "USDC"].includes(String(symbol || "").toUpperCase());
}

async function validateSendRecipient(symbol, address) {
  const requestId = state.sendValidation.requestId + 1;
  state.sendValidation = { pending: false, error: "", requestId };
  if (!needsEthAddressValidation(symbol) || !String(address || "").trim()) {
    renderSendValidationState();
    return;
  }

  state.sendValidation = { pending: true, error: "", requestId };
  renderSendValidationState();
  try {
    await invoke("validate_eth_address", { address: String(address).trim() });
    if (state.sendValidation.requestId === requestId) {
      state.sendValidation = { pending: false, error: "", requestId };
      renderSendValidationState();
    }
  } catch (error) {
    if (state.sendValidation.requestId === requestId) {
      state.sendValidation = {
        pending: false,
        error: error?.message || String(error || "Invalid Ethereum address"),
        requestId,
      };
      renderSendValidationState();
    }
  }
}

function renderSendValidationState() {
  const errorNode = document.getElementById("send-recipient-error");
  const reviewButton = document.getElementById("review-send-button");
  if (errorNode) {
    errorNode.textContent = state.sendValidation.pending
      ? "Checking address..."
      : state.sendValidation.error;
    errorNode.className = `mt-2 text-[11px] ${state.sendValidation.error ? "text-error" : "text-on-surface-variant"}`;
  }
  if (reviewButton) {
    const enabled = isSendScreenValid();
    reviewButton.disabled = !enabled;
    reviewButton.className = `mt-auto w-full rounded-full py-3 font-headline text-base font-extrabold transition-all ${enabled ? "kinetic-gradient text-on-primary active:scale-95" : "bg-[#333333] text-on-surface opacity-50 cursor-not-allowed"}`;
  }
}

function getActiveWalletName() {
  return state.activeWalletId || state.wallets[0]?.name || "Main Wallet";
}

function getWalletByName(name) {
  return state.wallets.find((wallet) => wallet.name === name) || null;
}

function getConfiguredTokens() {
  return state.tokenConfig.length ? state.tokenConfig : getDefaultTokenConfig();
}

function isTransferSupported(symbol) {
  return TRANSFER_SUPPORTED_SYMBOLS.includes(String(symbol || "").toUpperCase());
}

function getDisplayedPriceSymbols() {
  if (state.screen === screens.assetDetail) {
    return [getAssetMeta().symbol];
  }
  if (state.screen === screens.swap) {
    return [...new Set([state.swapPayAsset, state.swapReceiveAsset].filter(Boolean))];
  }
  return getEnabledTokens().map((token) => token.symbol);
}

function getTransactionsForSymbol(symbol) {
  return Array.isArray(state.transactions)
    ? state.transactions.filter((tx) => tx.symbol === symbol)
    : (state.transactions[symbol] || []);
}

function groupTransactionsBySymbol(transactions) {
  const grouped = {};
  (Array.isArray(transactions) ? transactions : []).forEach((tx) => {
    if (!tx?.symbol) {
      return;
    }
    if (!grouped[tx.symbol]) {
      grouped[tx.symbol] = [];
    }
    grouped[tx.symbol].push(tx);
  });
  return grouped;
}

function normalizeTimestamp(timestamp) {
  return helperNormalizeTimestamp(timestamp);
}

function trimTrailingZerosDecimal(value) {
  return helperTrimTrailingZerosDecimal(value);
}

function formatTransactionAmount(value) {
  return trimTrailingZerosDecimal(String(value ?? "0"));
}

function formatTransactionDate(timestamp) {
  return new Date(normalizeTimestamp(timestamp)).toLocaleString(undefined, {
    month: "short",
    day: "numeric",
    year: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
}

function isTransactionPending(tx) {
  return String(tx?.status || "").toLowerCase() !== "confirmed";
}

function formatTransactionFeeLabel(tx) {
  const fee = String(tx?.fee ?? "").trim();
  if (!fee) {
    return "-";
  }
  if (fee === "pending") {
    return "Pending";
  }
  if (/[A-Za-z]/.test(fee)) {
    return fee;
  }
  return `${trimTrailingZerosDecimal(fee)} ${tx.symbol}`;
}

function getPendingSendFee(symbol) {
  const limits = getCachedSendLimit(symbol);
  if (!limits) {
    return "Pending";
  }
  const feeAssetSymbol = String(limits.feeAssetSymbol || symbol).toUpperCase();
  const feeAmount = trimTrailingZerosDecimal(
    scaledBigIntToDecimalString(
      BigInt(limits.feeSmallest || "0"),
      getAssetDecimals(feeAssetSymbol)
    )
  );
  return `${feeAmount} ${feeAssetSymbol}`;
}

function getPendingSendFeeParts(symbol) {
  const limits = getCachedSendLimit(symbol);
  if (!limits) {
    return { label: "Pending", fiatLabel: "" };
  }

  const feeAssetSymbol = String(limits.feeAssetSymbol || symbol).toUpperCase();
  const feeAmount = Number(scaledBigIntToDecimalString(
    BigInt(limits.feeSmallest || "0"),
    getAssetDecimals(feeAssetSymbol)
  ));
  const feeLabel = getPendingSendFee(symbol);
  const price = Number(state.marketData[feeAssetSymbol.toLowerCase()]?.price ?? 0);
  const fiatLabel = Number.isFinite(feeAmount) && price > 0 ? formatUsd(feeAmount * price) : "";
  return { label: feeLabel, fiatLabel, asset: feeAssetSymbol, amount: feeAmount };
}

function getNetworkLabel(symbol) {
  switch (String(symbol || "").toUpperCase()) {
    case "BTC":
      return "Bitcoin mainnet";
    case "ETH":
    case "USDT":
    case "USDC":
      return "Ethereum mainnet";
    case "SOL":
      return "Solana mainnet";
    case "LTC":
      return "Litecoin mainnet";
    default:
      return `${String(symbol || "").toUpperCase()} network`;
  }
}

function renderFeeTierSelector(symbol) {
  const family = getFeeFamily(symbol);
  if (!family) {
    return "";
  }

  const pref = state.feePreferences[family];
  const tiers = state.feeTiers[family];
  const tierButtons = [
    ["slow", "Slow"],
    ["medium", "Medium"],
    ["fast", "Fast"],
    ["custom", "Custom"],
  ].map(([tier, label]) => `
    <button class="rounded-full px-3 py-1.5 text-[10px] font-semibold uppercase tracking-wider ${pref.tier === tier ? "bg-primary text-on-primary" : "bg-surface-container-highest text-on-surface-variant"}" data-fee-tier="${tier}">
      ${label}
    </button>
  `).join("");

  let tierValue = "Loading...";
  if (family === "BTC") {
    const rate = getSelectedBtcFeeRate();
    tierValue = rate ? `${rate} sat/vB` : "Unavailable";
  } else if (family === "ETH") {
    const fee = getSelectedEthFee();
    tierValue = fee ? `${weiToGweiLabel(fee.tip)} tip / ${weiToGweiLabel(fee.cap)} cap gwei` : "Unavailable";
  } else if (family === "SOL") {
    tierValue = `${getSelectedSolPriorityFee()} micro-lamports/CU`;
  }

  const customMarkup = pref.tier === "custom" && family === "BTC" ? `
    <input id="btc-custom-fee-input" class="mt-3 w-full rounded-xl border border-outline-variant bg-surface-container-highest px-3 py-2 text-sm text-on-surface outline-none" type="number" min="1" step="1" placeholder="sat/vB" value="${escapeHtml(pref.customSatPerVb)}" ${PRIVATE_INPUT_ATTRIBUTES} />
  ` : pref.tier === "custom" && family === "ETH" ? `
    <div class="mt-3 grid grid-cols-2 gap-2">
      <input id="eth-custom-tip-input" class="rounded-xl border border-outline-variant bg-surface-container-highest px-3 py-2 text-sm text-on-surface outline-none" type="number" min="0" step="any" placeholder="Tip gwei" value="${escapeHtml(pref.customTipGwei)}" ${PRIVATE_INPUT_ATTRIBUTES} />
      <input id="eth-custom-cap-input" class="rounded-xl border border-outline-variant bg-surface-container-highest px-3 py-2 text-sm text-on-surface outline-none" type="number" min="0" step="any" placeholder="Cap gwei" value="${escapeHtml(pref.customCapGwei)}" ${PRIVATE_INPUT_ATTRIBUTES} />
    </div>
  ` : pref.tier === "custom" && family === "SOL" ? `
    <input id="sol-custom-fee-input" class="mt-3 w-full rounded-xl border border-outline-variant bg-surface-container-highest px-3 py-2 text-sm text-on-surface outline-none" type="number" min="0" step="1" placeholder="micro-lamports/CU" value="${escapeHtml(pref.customMicrolamports)}" ${PRIVATE_INPUT_ATTRIBUTES} />
  ` : "";

  return `
    <div class="mt-4 rounded-[1.25rem] bg-surface-container-low p-4">
      <div class="mb-3 flex items-center justify-between gap-3">
        <span class="text-[11px] font-semibold uppercase tracking-wider text-on-surface-variant">Network Fee</span>
        <span class="text-right text-[11px] text-on-surface">${escapeHtml(tierValue)}</span>
      </div>
      <div class="flex flex-wrap gap-2">${tierButtons}</div>
      ${customMarkup}
      ${tiers === null ? `<div class="mt-2 text-[11px] text-on-surface-variant">Live fee tiers unavailable. Using fallback estimate.</div>` : ""}
    </div>
  `;
}

function computePortfolioTotal() {
  const enabledTokens = getEnabledTokens();
  return enabledTokens.reduce((sum, token) => {
    const key = token.symbol.toLowerCase();
    return sum + (getAssetBalance(token.symbol) * Number(state.marketData[key]?.price ?? 0));
  }, 0);
}

function updatePriceDom() {
  document.querySelectorAll("[data-asset-price]").forEach((el) => {
    const symbol = String(el.dataset.assetPrice || "").toUpperCase();
    const price = state.marketData[symbol.toLowerCase()]?.price;
    if (price !== undefined && price !== null) {
      el.textContent = formatUsd(price);
    }
  });

  document.querySelectorAll("[data-price-change]").forEach((el) => {
    const symbol = String(el.dataset.priceChange || el.dataset.symbol || "").toUpperCase();
    const change = Number(state.marketData[symbol.toLowerCase()]?.change24h ?? Number.NaN);
    if (!Number.isNaN(change)) {
      el.textContent = `${change >= 0 ? "+" : ""}${change.toFixed(2)}%`;
      el.style.color = change >= 0 ? "#1D9E75" : "#ff6e84";
    }
  });

  const totalEl = document.getElementById("portfolio-total");
  if (totalEl && state.portfolioTotal !== undefined) {
    totalEl.textContent = maskedValue(formatUsd(state.portfolioTotal));
  }
}

function getAddressForToken(symbol) {
  const upper = String(symbol || "").toUpperCase();
  if (upper === "BTC") return state.walletInfo?.btcAddress || "";
  if (upper === "ETH" || upper === "USDT" || upper === "USDC") return state.walletInfo?.ethAddress || "";
  if (upper === "SOL") return state.walletInfo?.solAddress || "";
  if (upper === "LTC") return state.walletInfo?.ltcAddress || "";
  return "";
}

async function fetchAndUpdateBalances() {
  await loadBalances();
  if (state.sendForm.assetKey) {
    await refreshSendLimits(state.sendForm.assetKey);
  }
  state.portfolioTotal = computePortfolioTotal();
  document.querySelectorAll("[data-asset-balance]").forEach((el) => {
    const symbol = String(el.dataset.assetBalance || "").toUpperCase();
    el.textContent = maskedValue(formatAssetBalance(symbol));
  });
  updatePriceDom();
}

async function fetchAndUpdatePrices() {
  const priceData = await loadAssetSummary();
  state.portfolioTotal = computePortfolioTotal();
  const enabledSymbols = getEnabledTokens().map((token) => token.symbol);
  state.prices = Object.fromEntries(
    enabledSymbols.map((symbol) => [symbol, Number(state.marketData[symbol.toLowerCase()]?.price ?? 0)])
  );
  updatePriceDom();
}

async function fetchAndUpdateTransactions() {
  const enabledTokens = getEnabledTokens();
  const fetches = enabledTokens
    .map((token) => {
      const address = getAddressForToken(token.symbol);
      if (!address) {
        return null;
      }
      const latestKnown = getTransactionsForSymbol(token.symbol)[0]?.txId || getTransactionsForSymbol(token.symbol)[0]?.tx_id || null;
      return invoke("fetch_recent_transactions", {
        symbol: token.symbol,
        address,
        lastSeenTxid: latestKnown,
        password: state.pin,
      })
        .then((recent) => ({ token, recent: Array.isArray(recent) ? recent : [] }))
        .catch(() => ({ token, recent: [] }));
    })
    .filter(Boolean);
  const results = await Promise.all(fetches);
  for (const { recent } of results) {
    for (const tx of recent.reverse()) {
      const normalized = {
        type: tx.txType || tx.tx_type,
        symbol: tx.symbol,
        amount: tx.amount,
        address: tx.address,
        timestamp: normalizeTimestamp(tx.timestamp),
        txId: tx.txId || tx.tx_id,
        fee: tx.fee,
        status: tx.status,
        network: tx.network,
      };
      if (getTransactionsForSymbol(normalized.symbol).some((existing) => (existing.txId || existing.tx_id) === normalized.txId)) {
        continue;
      }
      addTransaction(normalized);
      await invoke("add_transaction", {
          tx: {
            txType: normalized.type,
            symbol: normalized.symbol,
            amount: normalized.amount,
            address: normalized.address,
            timestamp: Math.floor(normalized.timestamp / 1000),
            txId: normalized.txId,
            fee: normalized.fee,
            status: normalized.status,
          network: normalized.network,
        },
        password: state.pin,
      }).catch(() => {});
    }
  }
}

function clearRefreshIntervals() {
  state.refreshIntervals.forEach((id) => clearInterval(id));
  state.refreshIntervals = [];
  state.intervalsStarted = false;
}

function startRefreshIntervals() {
  if (state.intervalsStarted) {
    return;
  }
  clearRefreshIntervals();
  if (!state.walletInfo) {
    return;
  }
  state.intervalsStarted = true;

  state.refreshIntervals.push(setInterval(async () => {
    if (state.walletInfo && [screens.dashboard, screens.assetDetail, screens.swap].includes(state.currentScreen)) {
      await fetchAndUpdateBalances();
      const totalEl = document.getElementById("portfolio-total");
      if (totalEl) {
        totalEl.textContent = maskedValue(formatUsd(state.portfolioTotal || 0));
      }
    }
  }, 30000));

  state.refreshIntervals.push(setInterval(async () => {
    if (state.walletInfo) {
      await fetchAndUpdatePrices();
      const totalEl = document.getElementById("portfolio-total");
      if (totalEl) {
        totalEl.textContent = maskedValue(formatUsd(state.portfolioTotal || 0));
      }
    }
  }, 20000));

  state.refreshIntervals.push(setInterval(async () => {
    if (state.walletInfo && [screens.dashboard, screens.assetDetail].includes(state.currentScreen)) {
      await fetchAndUpdateTransactions();
    }
  }, 60000));
}

function getTransactionExplorerUrl(tx) {
  switch (tx.symbol) {
    case "BTC":
      return `https://mempool.space/tx/${tx.txId}`;
    case "ETH":
    case "USDT":
    case "USDC":
      return `https://etherscan.io/tx/${tx.txId}`;
    case "SOL":
      return `https://solscan.io/tx/${tx.txId}`;
    case "LTC":
      return `https://blockchair.com/litecoin/transaction/${tx.txId}`;
    default:
      return "#";
  }
}

function ethToWeiString(amount) {
  const value = String(amount ?? "").trim();
  if (!value || Number(value) <= 0) {
    return "0";
  }

  const [wholePartRaw, fractionalPartRaw = ""] = value.split(".");
  const wholePart = wholePartRaw === "" ? "0" : wholePartRaw;
  const fractionalPart = `${fractionalPartRaw}000000000000000000`.slice(0, 18);
  return (BigInt(wholePart) * 10n ** 18n + BigInt(fractionalPart)).toString();
}

function addTransaction(entry) {
  if (Array.isArray(state.transactions) || !state.transactions || typeof state.transactions !== "object") {
    state.transactions = {};
  }
  if (!state.transactions[entry.symbol]) {
    state.transactions[entry.symbol] = [];
  }
  state.transactions[entry.symbol] = [entry, ...state.transactions[entry.symbol]];
}

function addLocalPendingTransaction({ symbol, amount, address, txId, network }) {
  addTransaction({
    type: "sent",
    amount: amount || "0.00",
    symbol,
    address,
    timestamp: Date.now(),
    txId,
    fee: getPendingSendFee(symbol),
    status: "pending",
    network,
    fiatValueAtTime: getFiatValueAtSendTime(),
  });
}

function getEnabledTokens() {
  const configMap = new Map(getConfiguredTokens().map((token) => [token.symbol, token]));
  return getAllTokens()
    .filter((token) => configMap.get(token.symbol)?.enabled)
    .map((token) => ({
      ...token,
      enabled: true,
    }));
}

function getSwapTokens() {
  const enabledTokens = getEnabledTokens();
  return enabledTokens.length ? enabledTokens : ALL_TOKENS.slice(0, 6);
}

function getAlternateSwapSymbol(currentSymbol) {
  const tokens = getSwapTokens();
  return tokens.find((token) => token.symbol !== currentSymbol)?.symbol ?? currentSymbol;
}

function getSwapQuote() {
  return state.swapQuote;
}

function getSwapTargetAddress(symbol) {
  const upperSymbol = String(symbol || "").toUpperCase();
  if (upperSymbol === "BTC") {
    return state.walletInfo?.btcAddress || "";
  }
  if (upperSymbol === "ETH" || upperSymbol === "USDT" || upperSymbol === "USDC") {
    return state.walletInfo?.ethAddress || "";
  }
  if (upperSymbol === "SOL") {
    return state.walletInfo?.solAddress || "";
  }
  if (upperSymbol === "LTC") {
    return state.walletInfo?.ltcAddress || "";
  }
  return "";
}

function clearSwapTimers() {
  if (state.swapQuoteTimer) {
    clearTimeout(state.swapQuoteTimer);
    state.swapQuoteTimer = null;
  }
  if (state.swapStatusTimer) {
    clearTimeout(state.swapStatusTimer);
    state.swapStatusTimer = null;
  }
}

function resetSwapFlow({ preserveAssets = true } = {}) {
  clearSwapTimers();
  state.swapStep = "quote";
  state.swapQuote = null;
  state.swapQuoteError = "";
  state.swapQuoteLoading = false;
  state.swapOrder = null;
  state.swapStatus = "";
  state.swapBroadcastTxId = "";
  state.swapReceiveAmount = "0.00";
  if (!preserveAssets) {
    state.swapPayAsset = "BTC";
    state.swapReceiveAsset = "ETH";
    state.swapAmount = "";
  }
}

function isSwapValid() {
  const amount = Number.parseFloat(state.swapAmount || "0");
  if (!amount || amount <= 0) return false;
  if (!state.swapQuote) return false;
  if (state.swapQuoteLoading) return false;
  if (amount < Number.parseFloat(String(state.swapQuote.minAmount ?? state.swapQuote.min_amount ?? 0))) return false;
  if (amount > Number.parseFloat(String(state.swapQuote.maxAmount ?? state.swapQuote.max_amount ?? Number.POSITIVE_INFINITY))) return false;
  if (state.swapPayAsset === state.swapReceiveAsset) return false;
  return true;
}

function syncSwapQuoteDom() {
  const loadingEl = document.getElementById("swap-quote-loading");
  const quoteRateEl = document.getElementById("swap-quote-rate");
  const receiveEl = document.getElementById("swap-receive-amount");

  if (loadingEl && quoteRateEl) {
    if (state.swapQuoteLoading) {
      loadingEl.style.display = "block";
      quoteRateEl.style.display = "none";
    } else {
      loadingEl.style.display = "none";
      quoteRateEl.style.display = "block";
      if (state.swapQuote) {
        quoteRateEl.textContent =
          `1 ${state.swapPayAsset} ≈ ${Number(state.swapQuote.rate || 0).toFixed(6)} ${state.swapReceiveAsset}`;
      } else if (state.swapQuoteError) {
        quoteRateEl.textContent = "";
      } else {
        quoteRateEl.textContent = "";
      }
    }
  }

  if (receiveEl) {
    if (state.swapQuoteLoading) {
      receiveEl.textContent = "Fetching quote...";
    } else if (state.swapQuoteError) {
      receiveEl.textContent = "Quote unavailable";
    } else {
      receiveEl.textContent = state.swapReceiveAmount || "0.00";
    }
  }

  const reviewBtn = document.getElementById("review-swap-btn") || document.getElementById("swap-review-button");
    if (reviewBtn) {
      const valid = isSwapValid();
      reviewBtn.disabled = !valid;
      reviewBtn.style.opacity = valid ? "1" : "0.5";
      reviewBtn.style.cursor = valid ? "pointer" : "not-allowed";
      reviewBtn.className = `mt-auto w-full rounded-full py-3 font-headline text-base font-extrabold transition-all ${
        valid
          ? "kinetic-gradient cursor-pointer text-on-primary active:scale-95"
          : "cursor-not-allowed bg-[#333333] text-on-surface opacity-50"
      }`;
  }
}

function isSwapBroadcastSupported(symbol) {
  const upperSymbol = String(symbol || "").toUpperCase();
  return ["BTC", "ETH", "SOL", "LTC", "USDT", "USDC"].includes(upperSymbol);
}

function getSwapStatusTone(status) {
  switch (String(status || "").toLowerCase()) {
    case "settled":
      return "text-emerald-300";
    case "failed":
      return "text-error";
    case "processing":
      return "text-primary";
    default:
      return "text-on-surface-variant";
  }
}

async function loadSwapQuote() {
  state.swapReceiveAmount = state.swapReceiveAmount || "0.00";
  const amount = Number(state.swapAmount || 0);
  if (!(amount > 0) || state.swapPayAsset === state.swapReceiveAsset) {
    state.swapQuote = null;
    state.swapQuoteError = "";
    state.swapQuoteLoading = false;
    state.swapReceiveAmount = "0.00";
    syncSwapQuoteDom();
    return;
  }

  state.swapQuoteLoading = true;
  state.swapQuoteError = "";
  syncSwapQuoteDom();

  try {
      const quote = await invoke("fetch_swap_quote", {
        fromSymbol: state.swapPayAsset.toLowerCase(),
        toSymbol: state.swapReceiveAsset.toLowerCase(),
        amount,
      });
      state.swapQuote = {
        ...quote,
        minAmount: Number.parseFloat(String(quote?.minAmount ?? quote?.min_amount ?? 0)),
        maxAmount: Number.parseFloat(String(quote?.maxAmount ?? quote?.max_amount ?? Number.POSITIVE_INFINITY)),
        rate: Number.parseFloat(String(quote?.rate ?? 0)),
      };
    state.swapQuoteError = "";
    state.swapReceiveAmount = state.swapQuote?.rate
      ? (Number.parseFloat(state.swapAmount || "0") * Number(state.swapQuote.rate)).toFixed(6)
      : "0.00";
    const receiveEl = document.getElementById("swap-receive-amount");
    if (receiveEl) {
      receiveEl.textContent = state.swapReceiveAmount;
    } else if (state.screen === screens.swap && state.swapStep === "quote") {
      render();
      setTimeout(() => {
        const el = document.getElementById("swap-receive-amount");
        if (el) {
          el.textContent = state.swapReceiveAmount || "0.00";
        }
      }, 50);
    }
    syncSwapQuoteDom();
  } catch (error) {
    state.swapQuote = null;
    state.swapQuoteError = error?.message || String(error);
    state.swapReceiveAmount = "0.00";
  } finally {
    state.swapQuoteLoading = false;
    syncSwapQuoteDom();
    const el = document.getElementById("swap-receive-amount");
    if (el) {
      el.textContent = state.swapReceiveAmount || "0.00";
    }
  }
}

function scheduleSwapQuoteRefresh() {
  if (state.swapStep !== "quote") {
    return;
  }
  if (state.swapQuoteTimer) {
    clearTimeout(state.swapQuoteTimer);
  }
  state.swapQuoteTimer = setTimeout(() => {
    state.swapQuoteTimer = null;
    void loadSwapQuote();
  }, 500);
}

async function pollSwapStatus() {
  if (!state.swapOrder?.id) {
    return;
  }

  try {
    state.swapStatus = await invoke("get_swap_status", { shiftId: state.swapOrder.id });
    render();
    if (!["settled", "failed"].includes(String(state.swapStatus).toLowerCase())) {
      state.swapStatusTimer = setTimeout(() => {
        state.swapStatusTimer = null;
        void pollSwapStatus();
      }, 10_000);
    }
  } catch (error) {
    state.swapStatus = error?.message || String(error);
    render();
  }
}

function ensureSwapAssetsValid() {
  const tokens = getSwapTokens();
  const availableSymbols = new Set(tokens.map((token) => token.symbol));

  if (!availableSymbols.has(state.swapPayAsset)) {
    state.swapPayAsset = tokens[0]?.symbol ?? "BTC";
  }

  if (!availableSymbols.has(state.swapReceiveAsset) || state.swapReceiveAsset === state.swapPayAsset) {
    state.swapReceiveAsset = getAlternateSwapSymbol(state.swapPayAsset);
  }
}

function getTokenConfigForSave() {
  const configMap = new Map(getConfiguredTokens().map((token) => [token.symbol, token]));
  return getAllTokens().map((token) => ({
    symbol: token.symbol,
    enabled: configMap.get(token.symbol)?.enabled ?? false,
    coingeckoId: token.coingeckoId,
    name: token.name || "",
    contractAddress: token.contractAddress || "",
    decimals: token.decimals || 0,
    chain: token.chain || "",
  }));
}

function getAllTokens() {
  const bySymbol = new Map(ALL_TOKENS.map((token) => [token.symbol, token]));
  getConfiguredTokens().forEach((token) => {
    if (!bySymbol.has(token.symbol)) {
      bySymbol.set(token.symbol, {
        symbol: token.symbol,
        name: token.name || token.symbol,
        coingeckoId: token.coingeckoId || "",
        icon: token.chain === "solana" ? "/cryptologos/sol.png" : "/cryptologos/eth.png",
        contractAddress: token.contractAddress,
        decimals: token.decimals,
        chain: token.chain,
      });
    }
  });
  return [...bySymbol.values()];
}

function toggleTokenEnabled(symbol) {
  const existing = [...getConfiguredTokens()];
  const index = existing.findIndex((token) => token.symbol === symbol);
  if (index >= 0) {
    existing[index] = { ...existing[index], enabled: !existing[index].enabled };
  } else {
    const token = getAllTokens().find((entry) => entry.symbol === symbol);
    if (!token) {
      return;
    }
    existing.push({
      symbol: token.symbol,
      enabled: true,
      coingeckoId: token.coingeckoId,
    });
  }
  state.tokenConfig = existing;
}

function renderBackButton(action = "back") {
  return `
    <button class="matte-icon-button absolute left-4 top-4 z-20 flex h-10 w-10 items-center justify-center rounded-full text-primary active:scale-95" data-action="${action}">
      <span class="material-symbols-outlined text-[1.35rem]">arrow_back</span>
    </button>
  `;
}

function renderDragRegion() {
  return renderDragRegionComponent({ screens, state });
}

async function resolveSendNameIfNeeded(symbol, address) {
  const value = String(address || "").trim();
  const upperSymbol = String(symbol || "").toUpperCase();
  state.resolvedRecipient = null;
  if ((upperSymbol === "ETH" || upperSymbol === "USDT" || upperSymbol === "USDC") && value.endsWith(".eth")) {
    state.sendValidation = { ...state.sendValidation, pending: true, error: "" };
    render();
    try {
      const resolved = await invoke("resolve_ens", { name: value, password: state.pin || null });
      state.resolvedRecipient = { name: value, address: resolved };
      state.sendValidation = { ...state.sendValidation, pending: false, error: "" };
    } catch (error) {
      state.sendValidation = { ...state.sendValidation, pending: false, error: error?.message || String(error) };
    }
    render();
    return;
  }
  if (upperSymbol === "SOL" && value.endsWith(".sol")) {
    state.sendValidation = { ...state.sendValidation, pending: true, error: "" };
    render();
    try {
      const resolved = await invoke("resolve_sns", { name: value, password: state.pin || null });
      state.resolvedRecipient = { name: value, address: resolved };
      state.sendValidation = { ...state.sendValidation, pending: false, error: "" };
    } catch (error) {
      state.sendValidation = { ...state.sendValidation, pending: false, error: error?.message || String(error) };
    }
    render();
  }
}

function getBackTarget() {
  if (state.modal && (state.modal.type === "send" || state.modal.type === "receive")) {
    return screens.assetDetail;
  }

  switch (state.screen) {
    case screens.pin:
    case screens.recovery:
    case screens.restore:
      return screens.startup;
    case screens.sendSelect:
      return screens.dashboard;
    case screens.sendForm:
      return screens.sendSelect;
    case screens.sendReview:
      return screens.sendForm;
    case screens.sendSuccess:
      return screens.dashboard;
    case screens.assetDetail:
      return screens.dashboard;
    default:
      return state.previousScreen || screens.startup;
  }
}

function resolveCoinId(asset) {
  return getAssetMeta(asset).coinGeckoId;
}

function getAssetMeta(assetKey = state.assetDetail) {
  const normalizedKey = String(assetKey ?? "").toLowerCase();
  const token =
    getAllTokens().find((entry) => entry.symbol.toLowerCase() === normalizedKey)
    || getAllTokens().find((entry) => entry.coingeckoId === normalizedKey)
    || getAllTokens().find((entry) => entry.symbol === "BTC");
    return {
      key: token.symbol.toLowerCase(),
      title: token.name,
      symbol: token.symbol,
      icon: token.symbol,
      logo: token.icon,
      coinGeckoId: token.coingeckoId,
      address:
        token.symbol === "BTC" ? state.walletInfo?.btcAddress
        : token.symbol === "ETH" ? state.walletInfo?.ethAddress
        : token.symbol === "SOL" ? state.walletInfo?.solAddress
        : token.symbol === "LTC" ? state.walletInfo?.ltcAddress
        : token.symbol === "USDT" || token.symbol === "USDC" ? state.walletInfo?.ethAddress
        : undefined,
    };
  }

function renderAssetLogo(assetKey, size = 32, extraClass = "") {
  const meta = getAssetMeta(assetKey);
  const safeSize = Number.isFinite(Number(size)) ? Math.max(16, Math.min(96, Number(size))) : 32;
  return `<img src="${escapeHtml(meta.logo)}" alt="${escapeHtml(meta.title)} logo" class="rounded-full ${escapeHtml(extraClass)}" style="width:${safeSize}px;height:${safeSize}px" />`;
}

function getRangeConfig(range) {
  const now = new Date();
  const startOfYear = new Date(now.getFullYear(), 0, 1);
  const daysSinceYearStart = Math.max(1, Math.ceil((now - startOfYear) / (1000 * 60 * 60 * 24)));

  switch (range) {
    case "1H":
      return { days: "1" };
    case "1D":
      return { days: "1" };
    case "1W":
      return { days: "7" };
    case "1M":
      return { days: "30" };
    case "YTD":
      return { days: String(daysSinceYearStart) };
    case "ALL":
      return { days: "365" };
    default:
      return { days: "1" };
  }
}

function formatUsd(value) {
  return helperFormatUsd(value);
}

function formatChartTimestamp(timestamp) {
  if (!timestamp) {
    return "Current price";
  }

  return new Date(timestamp).toLocaleString(undefined, {
    month: "short",
    day: "numeric",
    hour: "numeric",
    minute: "2-digit",
  });
}

function getDisplayedChartPoint(prices) {
  if (!Array.isArray(prices) || prices.length === 0) {
    return null;
  }

  const hoveredIndex = Number(state.chartCursor?.index);
  if (Number.isInteger(hoveredIndex) && hoveredIndex >= 0 && hoveredIndex < prices.length) {
    return prices[hoveredIndex];
  }

  return null;
}

function formatChartAxisPrice(value) {
  return `$${Number(value).toFixed(2)}`;
}

function formatChartXAxisLabel(timestamp, range) {
  const date = new Date(timestamp);
  switch (range) {
    case "1H":
    case "1D":
      return date.toLocaleTimeString(undefined, {
        hour: "numeric",
        minute: "2-digit",
      });
    case "1W":
    case "1M":
      return date.toLocaleDateString(undefined, {
        month: "short",
        day: "numeric",
      });
    case "YTD":
    case "ALL":
      return date.toLocaleDateString(undefined, {
        month: "short",
        year: "2-digit",
      });
    default:
      return date.toLocaleDateString();
  }
}

function buildSmoothPath(points) {
  if (points.length < 2) {
    return "";
  }

  let path = `M ${points[0].x.toFixed(2)} ${points[0].y.toFixed(2)}`;
  for (let index = 0; index < points.length - 1; index += 1) {
    const current = points[index];
    const next = points[index + 1];
    const previous = points[index - 1] ?? current;
    const afterNext = points[index + 2] ?? next;
    const controlPoint1X = current.x + (next.x - previous.x) / 6;
    const controlPoint1Y = current.y + (next.y - previous.y) / 6;
    const controlPoint2X = next.x - (afterNext.x - current.x) / 6;
    const controlPoint2Y = next.y - (afterNext.y - current.y) / 6;
    path += ` C ${controlPoint1X.toFixed(2)} ${controlPoint1Y.toFixed(2)}, ${controlPoint2X.toFixed(2)} ${controlPoint2Y.toFixed(2)}, ${next.x.toFixed(2)} ${next.y.toFixed(2)}`;
  }
  return path;
}

function buildChartSvg(prices, positive) {
  if (!Array.isArray(prices) || prices.length === 0) {
    return `<div class="flex h-full items-center justify-center text-xs text-on-surface-variant">No data available</div>`;
  }

  if (prices.length < 2) {
    return `<div class="flex h-full items-center justify-center text-xs text-on-surface-variant">No data available</div>`;
  }

  const width = 600;
  const height = 200;
  const plotHeight = 176;
  const values = prices.map(([, price]) => Number(price));
  const min = Math.min(...values);
  const max = Math.max(...values);
  const range = max - min || 1;
  const points = values.map((value, index) => {
    const x = (index / (values.length - 1)) * width;
    const y = plotHeight - ((value - min) / range) * plotHeight;
    return { x, y };
  });
  const linePath = buildSmoothPath(points);
  const areaPath = `${linePath} L ${points[points.length - 1].x.toFixed(2)} ${plotHeight.toFixed(2)} L ${points[0].x.toFixed(2)} ${plotHeight.toFixed(2)} Z`;
  const start = positive ? "#34d399" : "#f87171";
  const end = positive ? "#10b981" : "#ef4444";
  const hoveredIndex = Number(state.chartCursor?.index);
  const hoveredPoint = Number.isInteger(hoveredIndex) && hoveredIndex >= 0 && hoveredIndex < points.length ? points[hoveredIndex] : null;
  const hoveredSvgX = Number.isFinite(state.chartCursor?.svgX) ? state.chartCursor.svgX : hoveredPoint?.x ?? null;
  const xAxisIndexes = [0, Math.floor((prices.length - 1) / 3), Math.floor(((prices.length - 1) * 2) / 3), prices.length - 1];
  const xAxisLabels = [...new Set(xAxisIndexes)].map((index) => ({
    index,
    x: points[index].x,
    label: formatChartXAxisLabel(prices[index][0], state.assetRange),
  }));
  const pastPoints = hoveredPoint ? points.slice(0, hoveredIndex + 1) : [];
  const futurePoints = hoveredPoint ? points.slice(hoveredIndex) : [];
  const pastPath = pastPoints.length > 1 ? buildSmoothPath(pastPoints) : "";
  const futurePath = futurePoints.length > 1 ? buildSmoothPath(futurePoints) : "";

  return `
    <svg viewBox="0 0 ${width} ${height}" preserveAspectRatio="none" class="h-full w-full overflow-hidden" fill="none" xmlns="http://www.w3.org/2000/svg" aria-hidden="true">
      <defs>
        <linearGradient id="assetChartLine" x1="0" y1="0" x2="1" y2="1">
          <stop offset="0%" stop-color="${start}" />
          <stop offset="100%" stop-color="${end}" />
        </linearGradient>
        <linearGradient id="assetChartFill" x1="0" y1="0" x2="0" y2="1">
          <stop offset="0%" stop-color="${start}" stop-opacity="0.2" />
          <stop offset="100%" stop-color="${end}" stop-opacity="0" />
        </linearGradient>
        <filter id="glow">
          <feGaussianBlur stdDeviation="2" result="coloredBlur"/>
          <feMerge>
            <feMergeNode in="coloredBlur"/>
            <feMergeNode in="SourceGraphic"/>
          </feMerge>
        </filter>
      </defs>
      ${xAxisLabels
        .map(({ x, label }, index) => {
          const isLast = index === xAxisLabels.length - 1;
          const safeX = isLast ? Math.min(x, width - 8) : x;
          const anchor = isLast ? "end" : "middle";
          return `
            <text x="${safeX}" y="${height - 4}" text-anchor="${anchor}" font-size="9" fill="rgba(173,170,170,0.8)">${label}</text>
          `;
        })
        .join("")}
      <path d="${areaPath}" fill="url(#assetChartFill)"/>
      ${hoveredPoint ? `<path d="${pastPath}" stroke="url(#assetChartLine)" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" fill="none" filter="url(#glow)"/>` : ""}
      ${hoveredPoint ? `<path d="${futurePath}" stroke="rgba(173,170,170,0.35)" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" fill="none"/>` : `<path d="${linePath}" stroke="url(#assetChartLine)" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" fill="none" filter="url(#glow)"/>`}
      ${hoveredPoint && hoveredSvgX !== null ? `<rect x="${hoveredSvgX}" y="0" width="${Math.max(0, width - hoveredSvgX)}" height="${plotHeight}" fill="rgba(14,14,14,0.5)" />` : ""}
      ${hoveredPoint && hoveredSvgX !== null ? `<line x1="${hoveredSvgX}" x2="${hoveredSvgX}" y1="0" y2="${plotHeight}" stroke="rgba(255,255,255,0.45)" stroke-width="1" stroke-dasharray="3 3" />` : ""}
      ${hoveredPoint ? `<circle cx="${hoveredPoint.x}" cy="${hoveredPoint.y}" r="3" fill="${end}" stroke="#0e0e0e" stroke-width="1.5" />` : ""}
    </svg>
  `;
}

async function loadAssetSummary() {
  const cacheAge = Date.now() - Number(state.priceCache.timestamp || 0);
  if (state.priceCache.data && cacheAge < PRICE_CACHE_TTL) {
    applyAssetSummary(state.priceCache.data);
    return state.priceCache.data;
  }

  if (state.priceCache.promise) {
    const data = await state.priceCache.promise;
    applyAssetSummary(data);
    return data;
  }

  const symbols = [...new Set(getDisplayedPriceSymbols())];
  if (symbols.length === 0) {
    return {};
  }
  state.priceCache.promise = (async () => {
    const data = await invoke("fetch_prices", { symbols });
    if (data?.status?.error_code || data?.status?.error_message) {
      throw new Error(data.status.error_message || `Price API error ${data.status.error_code || ""}`.trim());
    }
    return data;
  })();

  try {
    const data = await state.priceCache.promise;
    const mergedData = {
      ...(state.priceCache.data || {}),
      ...(data || {}),
    };
    state.priceCache = {
      data: mergedData,
      timestamp: Date.now(),
      promise: null,
    };
    applyAssetSummary(mergedData);
    return mergedData;
  } catch (error) {
    state.priceCache.promise = null;
    throw error;
  }
}

function applyAssetSummary(data) {
  ALL_TOKENS.forEach((token) => {
    const key = token.symbol.toLowerCase();
    if (!state.marketData[key]) {
      state.marketData[key] = { price: null, change24h: null, chart: {}, loading: false, error: "" };
    }
    if (data[token.symbol]?.usd !== undefined) {
      state.marketData[key].price = data[token.symbol].usd;
    }
    if (data[token.symbol]?.usd_24h_change !== undefined) {
      state.marketData[key].change24h = data[token.symbol].usd_24h_change;
    }
  });
}

const PRIVATE_INPUT_ATTRIBUTES = `
  autocomplete="off"
  autocorrect="off"
  autocapitalize="off"
  spellcheck="false"
  data-lpignore="true"
  data-1p-ignore="true"
`;

async function fetchChartData(symbol, tab) {
  const normalizedSymbol = String(symbol || "").toUpperCase();
  const cacheKey = `${normalizedSymbol}_${tab}`;
  if (state.chartCache[cacheKey]) {
    return state.chartCache[cacheKey];
  }

  if (state.chartRequests[cacheKey]) {
    return state.chartRequests[cacheKey];
  }

  state.chartRequests[cacheKey] = (async () => {
    const prices = await invoke("fetch_chart", { symbol: normalizedSymbol, range: tab });
    state.chartCache[cacheKey] = prices;
    return prices;
  })();

  try {
    return await state.chartRequests[cacheKey];
  } catch {
    return [];
  } finally {
    delete state.chartRequests[cacheKey];
  }
}

async function loadAssetChart(assetKey, range) {
  const meta = getAssetMeta(assetKey);
  state.marketData[assetKey].chart[range] = await fetchChartData(meta.symbol, range);
}

async function prefetchAssetRanges(asset, ranges = ["1D", "1W", "1M"]) {
  const meta = getAssetMeta(asset);
  const assetKey = meta.key;
  await Promise.allSettled(
    ranges.map(async (range) => {
      const cacheKey = `${meta.symbol}_${range}`;
      if (state.marketData[assetKey]?.chart?.[range]?.length || state.chartCache[cacheKey] || state.chartRequests[cacheKey]) {
        return;
      }
      state.marketData[assetKey].chart[range] = await fetchChartData(meta.symbol, range);
    })
  );
}

async function prefetchVisibleCharts() {
  const symbols = getDisplayedPriceSymbols().slice(0, 6);
  await Promise.allSettled(
    symbols.map(async (symbol) => {
      const meta = getAssetMeta(symbol);
      const assetKey = meta.key;
      if (!state.marketData[assetKey]?.chart?.["1D"]?.length) {
        state.marketData[assetKey].chart["1D"] = await fetchChartData(meta.symbol, "1D");
      }
    })
  );
}

async function ensureAssetMarketData(forceChart = false) {
  const assetKey = state.assetDetail;
  const range = state.assetRange;
  const assetState = state.marketData[assetKey];
  const meta = getAssetMeta(assetKey);
  const chartKey = `${meta.symbol}_${range}`;
  const needsPrice = assetState.price === null || assetState.change24h === null;
  const needsChart = forceChart || (!assetState.chart[range]?.length && !state.chartCache[chartKey]);

  if ((!needsPrice && !needsChart) || assetState.loading) {
    return;
  }

  assetState.loading = true;
  assetState.error = "";

  try {
    const tasks = [];
    if (needsPrice) {
      tasks.push(loadAssetSummary());
    }
    if (needsChart) {
      tasks.push(loadAssetChart(assetKey, range));
    }
    if (tasks.length) {
      await Promise.all(tasks);
      render();
    }
  } catch (error) {
    assetState.error = "";
    assetState.chart[range] = [];
  } finally {
    assetState.loading = false;
  }
}

function setScreen(screen, options = {}) {
  const screenChanged = state.screen !== screen;
  if (screenChanged && options.trackPrevious !== false) {
    state.previousScreen = state.screen;
  }
  if (screenChanged && state.screen === screens.swap && screen !== screens.swap) {
    clearSwapTimers();
    closeDropdown();
  }
  state.screen = screen;
  state.currentScreen = screen;
  state.chartCursor = null;
  state.openDropdown = null;
  state.revealSensitive = false;
  if (screenChanged || options.force) {
    render();
  }

  void syncScreenProtection(screen);

  if (screen === screens.dashboard && state.pin && !state.walletDataLoaded) {
    void loadInitialWalletData().then(render).catch(() => {});
  }
  if ([screens.dashboard, screens.assetDetail, screens.manageTokens, screens.swap, screens.settings, screens.sendSelect, screens.sendForm, screens.sendReview, screens.sendSuccess].includes(screen) && state.pin && !state.tokenConfigLoaded) {
    void loadTokenConfig().then(render).catch(() => {});
  }
  if (screen === screens.dashboard && (state.marketData.btc.price === null || state.marketData.eth.price === null || (Date.now() - state.priceCache.timestamp) >= PRICE_CACHE_TTL)) {
    void loadAssetSummary().then(render).catch(() => {});
  }
  if (screen === screens.assetDetail) {
    void ensureAssetMarketData();
  }
}

function render() {
  app.innerHTML = `
    <div class="app-shell mx-auto h-screen w-full max-w-[960px] overflow-hidden text-on-background font-body">
      ${renderDragRegion()}
      ${renderScreen()}
      ${renderBottomNav()}
      ${renderModal()}
      ${renderToast()}
    </div>
  `;
  renderDropdownOverlay();
  bindEvents();
    attachDashboardAssetListener();
    attachUserMenuControls();
    attachSettingsControls();
    attachRestoreBackupControls();
    attachRestoreScreenControls();
    attachSendScreenControls();
    attachDropdownOverlayControls();
    attachVerifyPasswordControls();
    attachChangePasswordControls();
      attachLockPinControls();
      attachPinInputControls();
      attachPinContinueControls();
  if (state.screen === screens.swap) {
    updateSwapScreenUI();
    syncSwapQuoteDom();
  }
  fillQrPlaceholders(app);
    }

function getActiveBottomNavTab() {
  if (state.screen === screens.swap) return "swap";
  if (state.screen === screens.settings) return "settings";
  return "vault";
}

function renderDropdownOverlay() {
  if (!dropdownOverlay) {
    return;
  }

  if (!state.openDropdown || state.screen !== screens.swap) {
    closeDropdown();
    return;
  }

  renderDropdownInOverlay(state.openDropdown.type, getSwapTokens(), state.openDropdown.anchorRect);
}

function closeDropdown() {
  state.openDropdown = null;
  if (!dropdownOverlay) {
    return;
  }
  dropdownOverlay.style.pointerEvents = "none";
  dropdownOverlay.innerHTML = "";
}

function openDropdown(type, buttonEl) {
  const rect = buttonEl.getBoundingClientRect();
  state.openDropdown = {
    type,
    anchorRect: {
      top: rect.top,
      bottom: rect.bottom,
      left: rect.left,
      width: rect.width,
    },
  };
  renderDropdownInOverlay(type, getSwapTokens(), state.openDropdown.anchorRect);
}

function renderSwapTriggerContent(meta) {
  return `${renderAssetLogo(meta.key, 18)}<span class="font-label text-[10px] font-semibold uppercase tracking-wider text-on-surface">${escapeHtml(meta.symbol)}</span><span class="material-symbols-outlined text-sm text-on-surface-variant">expand_more</span>`;
}

function renderDropdownInOverlay(type, items, anchorRect) {
  if (!dropdownOverlay || !anchorRect) {
    return;
  }

  const positionStyle = type === "pay"
    ? `top:${anchorRect.bottom}px;left:${anchorRect.left}px;width:${anchorRect.width}px;`
    : `bottom:${window.innerHeight - anchorRect.top}px;left:${anchorRect.left}px;width:${anchorRect.width}px;top:auto;`;

  dropdownOverlay.innerHTML = `
    <div id="overlay-backdrop" style="position:fixed;top:0;left:0;width:100%;height:100%;background:rgba(2,4,8,0.16);backdrop-filter:blur(4px);"></div>
    <div id="dropdown-list" style="position:fixed;${positionStyle}min-width:160px;max-height:250px;overflow-y:auto;background:linear-gradient(180deg, rgba(14,20,28,0.97), rgba(9,13,19,0.98));border:1px solid rgba(255,255,255,0.05);border-radius:16px;z-index:9999;-ms-overflow-style:none;scrollbar-width:none;box-shadow:0 20px 48px rgba(0,0,0,0.4), inset 0 1px 0 rgba(255,255,255,0.04);">
      ${items.map((token) => `
        <div class="dropdown-item" data-symbol="${escapeHtml(token.symbol)}" style="padding:12px 14px;display:flex;align-items:center;gap:10px;cursor:pointer;">
          <img src="${escapeHtml(token.icon)}" style="width:24px;height:24px;border-radius:50%" alt="${escapeHtml(token.symbol)}"/>
          <span class="text-sm text-on-surface">${escapeHtml(token.name)}</span>
        </div>
      `).join("")}
    </div>
  `;
  dropdownOverlay.style.pointerEvents = "auto";

  const backdrop = document.getElementById("overlay-backdrop");
  if (backdrop) {
    backdrop.addEventListener("click", closeDropdown);
  }

  dropdownOverlay.querySelectorAll(".dropdown-item").forEach((item) => {
    item.addEventListener("click", (event) => {
      event.stopPropagation();
      const symbol = item.dataset.symbol;
      if (!symbol) {
        return;
      }

        if (type === "pay") {
          state.swapPayAsset = symbol;
          if (state.swapPayAsset === state.swapReceiveAsset) {
            state.swapReceiveAsset = getAlternateSwapSymbol(state.swapPayAsset);
          }
      } else {
        state.swapReceiveAsset = symbol;
        if (state.swapReceiveAsset === state.swapPayAsset) {
          state.swapPayAsset = getAlternateSwapSymbol(state.swapReceiveAsset);
        }
        }

        closeDropdown();
        state.swapReceiveAmount = "0.00";
        state.swapQuote = null;
        state.swapQuoteError = "";
        updateSwapScreenUI();
        scheduleSwapQuoteRefresh();
      });
    });
  }

function updateSwapScreenUI() {
  if (state.screen !== screens.swap || state.swapStep !== "quote") {
    return;
  }

  ensureSwapAssetsValid();
  const payMeta = getAssetMeta(state.swapPayAsset);
  const receiveMeta = getAssetMeta(state.swapReceiveAsset);
  const payTrigger = document.getElementById("swap-pay-trigger");
  const receiveTrigger = document.getElementById("swap-receive-trigger");
  const amountInput = app.querySelector("[data-swap-amount]");
  const balanceLabel = document.getElementById("swap-balance-label");
  const receiveOutput = document.getElementById("swap-receive-output");
  const reviewButton = document.getElementById("swap-review-button");
  const quoteRate = document.getElementById("swap-quote-rate");
  const quoteLimits = document.getElementById("swap-quote-limits");
  const quoteHint = document.getElementById("swap-quote-hint");

  if (payTrigger) {
    payTrigger.innerHTML = renderSwapTriggerContent(payMeta);
  }
  if (receiveTrigger) {
    receiveTrigger.innerHTML = renderSwapTriggerContent(receiveMeta);
  }

  const swapAmount = String(state.swapAmount ?? "").trim();
  const availableBalance = getAssetBalance(state.swapPayAsset);
  const parsedAmount = Number(swapAmount);
  const hasAmount = swapAmount !== "" && Number.isFinite(parsedAmount);
  const exceedsBalance = hasAmount && parsedAmount > availableBalance;
  const hasValidAmount = hasAmount && parsedAmount > 0 && parsedAmount <= availableBalance;
  const quote = getSwapQuote();
  const reviewEnabled = isSwapValid();

  if (balanceLabel) {
    balanceLabel.textContent = `Balance: ${formatAssetBalance(state.swapPayAsset)}`;
    balanceLabel.className = `mt-2 text-[11px] ${exceedsBalance ? "text-error" : "text-on-surface-variant"}`;
  }
  if (receiveOutput && !state.swapQuoteLoading && !state.swapQuoteError) {
    receiveOutput.textContent = state.swapReceiveAmount || "0.00";
  }
  if (amountInput) {
    amountInput.className = `w-full bg-transparent font-headline text-4xl font-extrabold tracking-tight outline-none placeholder:text-on-surface-variant/40 ${exceedsBalance ? "text-error" : "text-on-surface"}`;
  }
  if (reviewButton) {
    reviewButton.disabled = !reviewEnabled;
    reviewButton.className = `mt-auto w-full rounded-full py-3 font-headline text-base font-extrabold transition-all ${reviewEnabled ? "kinetic-gradient cursor-pointer text-on-primary active:scale-95" : "cursor-not-allowed bg-[#333333] text-on-surface opacity-50"}`;
  }
  if (quoteRate) {
    if (!state.swapQuoteLoading) {
      if (state.swapQuoteError) {
        quoteRate.textContent = "";
      } else if (quote) {
        quoteRate.textContent = `1 ${quote.fromSymbol} ≈ ${Number(quote.rate || 0).toFixed(6)} ${quote.toSymbol}`;
      } else {
        quoteRate.textContent = "";
      }
    }
  }
  if (quoteLimits) {
    quoteLimits.textContent = quote
      ? `Min ${Number(quote.minAmount || 0).toFixed(6)} ${quote.fromSymbol} • Max ${Number(quote.maxAmount || 0).toFixed(6)} ${quote.fromSymbol}`
      : "";
  }
  if (quoteHint) {
    quoteHint.textContent = "";
    quoteHint.className = "hidden";
  }
  if (!hasValidAmount) {
    state.swapQuote = null;
    state.swapQuoteError = "";
    state.swapQuoteLoading = false;
  }
}

function renderToast() {
  return renderToastComponent({ escapeHtml, state });
}

function showToast(message) {
  state.toast = message;
  render();
  if (state.toastTimer) {
    clearTimeout(state.toastTimer);
  }
  state.toastTimer = setTimeout(() => {
    state.toast = "";
    state.toastTimer = null;
    render();
  }, 2400);
}

function showPersistentToast(message) {
  state.toast = message;
  if (state.toastTimer) {
    clearTimeout(state.toastTimer);
    state.toastTimer = null;
  }
  render();
}

function clearClipboardTimers() {
  if (clipboardAutoClearTimer) {
    clearTimeout(clipboardAutoClearTimer);
    clipboardAutoClearTimer = null;
  }
  if (clipboardToastTimer) {
    clearInterval(clipboardToastTimer);
    clipboardToastTimer = null;
  }
}

async function copyWithAutoClear(text, label = "Copied") {
  const value = String(text || "");
  if (!value) {
    return;
  }

  await navigator.clipboard.writeText(value);
  clearClipboardTimers();

  const updateToast = () => {
    const remainingSeconds = Math.max(0, Math.ceil((clearAt - Date.now()) / 1000));
    showPersistentToast(`${label} copied. Clipboard clears in ${remainingSeconds}s.`);
  };

  const clearAt = Date.now() + CLIPBOARD_AUTO_CLEAR_MS;
  updateToast();
  clipboardToastTimer = setInterval(updateToast, 1000);
  clipboardAutoClearTimer = setTimeout(async () => {
    clearClipboardTimers();
    try {
      await navigator.clipboard.writeText("");
      showToast("Clipboard cleared.");
    } catch {
      showToast("Clipboard auto-clear failed.");
    }
  }, CLIPBOARD_AUTO_CLEAR_MS);
}

function requirePassword(action) {
  state.modal = {
    type: "verifyPassword",
    password: "",
    error: "",
    onSuccess: action,
  };
  render();
}

async function submitVerifyPasswordModal() {
  if (state.modal?.type !== "verifyPassword") {
    return;
  }

  const passwordInput = document.getElementById("verify-password-input");
  const password = String(passwordInput?.value || state.modal.password || "");
  if (!password) {
    state.modal = { ...state.modal, error: "Enter your PIN to continue." };
    render();
    return;
  }

  const action = state.modal.onSuccess;
  state.modal = { ...state.modal, loading: true, error: "" };
  render();
  try {
    const verified = await invoke("verify_password", { password });
    if (!verified) {
      state.modal = { ...state.modal, loading: false, error: "PIN verification failed." };
      render();
      return;
    }
    state.modal = null;
    render();
    if (typeof action === "function") {
      await action(password);
    }
  } catch (error) {
    state.modal = { ...state.modal, loading: false, error: error?.message || String(error) };
    render();
  } finally {
    if (passwordInput) {
      passwordInput.value = "";
    }
  }
}

function showError(message) {
  const el = document.createElement("div");
  el.style.cssText = "position:fixed;top:20px;left:50%;transform:translateX(-50%);background:#a70138;color:white;padding:12px 20px;border-radius:8px;z-index:9999;font-size:13px;";
  el.textContent = message;
  document.body.appendChild(el);
  setTimeout(() => el.remove(), 4000);
}

async function refreshWalletManifest() {
  const wallets = await invoke("get_wallet_addresses_cached", { password: state.pin });
  state.wallets = Array.isArray(wallets) ? wallets : [];
  state.walletDataLoaded = true;
  if (state.wallets.length === 0) {
    state.activeWalletId = "Main Wallet";
    return;
  }

  const stillExists = state.wallets.some((wallet) => wallet.name === state.activeWalletId);
  state.activeWalletId = stillExists ? state.activeWalletId : state.wallets[0].name;
}

async function loadBalances() {
  const addresses = {};
  if (state.walletInfo?.btcAddress) {
    addresses.BTC = state.walletInfo.btcAddress;
  }
  if (state.walletInfo?.ethAddress) {
    addresses.ETH = state.walletInfo.ethAddress;
    addresses.USDT = state.walletInfo.ethAddress;
    addresses.USDC = state.walletInfo.ethAddress;
  }
  if (state.walletInfo?.solAddress) {
    addresses.SOL = state.walletInfo.solAddress;
  }
  if (state.walletInfo?.ltcAddress) {
    addresses.LTC = state.walletInfo.ltcAddress;
  }

  if (Object.keys(addresses).length === 0) {
    state.balances = {};
    return;
  }

  const result = await invoke("fetch_balances", { addresses, password: state.pin });
  state.balances = result ?? {};
  Object.keys(state.balances).forEach((symbol) => {
    const balance = Number(state.balances[symbol] ?? 0);
    const el = document.querySelector(`[data-asset-balance="${symbol}"]`);
    if (el) {
      el.textContent = maskedValue(`${formatTokenAmount(balance, { asset: symbol })} ${symbol}`);
    }
  });
  state.portfolioTotal = computePortfolioTotal();
}

async function loadTxHistory() {
  const txHistory = await invoke("get_tx_history", { password: state.pin });
  state.transactions = groupTransactionsBySymbol(
    (txHistory || []).map((tx) => ({
      ...tx,
      timestamp: normalizeTimestamp(tx.timestamp),
    }))
  );
}

async function loadTokenConfig() {
  if (!state.pin) {
    state.tokenConfig = getDefaultTokenConfig();
    state.screenshotProtection = true;
    state.hideBalances = false;
    state.tokenConfigLoaded = true;
    ensureSwapAssetsValid();
    await syncScreenProtection();
    return;
  }

  const settings = await invoke("get_app_settings", { password: state.pin });
  state.tokenConfig = Array.isArray(settings?.enabledTokens) && settings.enabledTokens.length
    ? settings.enabledTokens
    : getDefaultTokenConfig();
  state.screenshotProtection = settings?.screenshotProtection ?? true;
  state.hideBalances = settings?.hideBalances ?? false;
  state.idleTimeoutMinutes = Number(settings?.idleTimeoutMinutes ?? 5);
  state.customRpc = settings?.customRpc || { btcRpcUrl: "", ethRpcUrl: "", solRpcUrl: "", ltcRpcUrl: "" };
  state.socks5ProxyUrl = settings?.socks5ProxyUrl || "";
  state.tokenConfigLoaded = true;
  ensureSwapAssetsValid();
  await syncScreenProtection();
}

async function persistAppSettings() {
  if (!state.pin) {
    return;
  }
  const command = state.sessionToken ? "save_app_settings_with_session" : "save_app_settings_cmd";
  const credentials = state.sessionToken
    ? { sessionToken: state.sessionToken }
    : { password: state.pin };
  await invoke(command, {
    ...credentials,
    settings: {
      enabledTokens: getTokenConfigForSave(),
      screenshotProtection: state.screenshotProtection,
      hideBalances: state.hideBalances,
      idleTimeoutMinutes: state.idleTimeoutMinutes,
      customRpc: state.customRpc,
      socks5ProxyUrl: state.socks5ProxyUrl || null,
    },
  });
  state.feeTiers = {};
}

function persistAppSettingsInBackground() {
  state.settingsPersisting = true;
  void persistAppSettings()
    .catch((error) => showToast(error?.message || String(error)))
    .finally(() => {
      state.settingsPersisting = false;
      if (state.screen === screens.settings) {
        render();
      }
    });
}

async function startWalletSession(password = state.pin) {
  if (!password) {
    state.sessionToken = null;
    return;
  }
  state.sessionToken = await invoke("start_wallet_session", { password });
}

function requireSessionToken() {
  if (!state.sessionToken) {
    throw new Error("Session expired; unlock again.");
  }
  return state.sessionToken;
}

async function loadAddressBook() {
  if (!state.pin) {
    state.addressBook = [];
    return;
  }
  state.addressBook = await invoke("get_address_book", { password: state.pin }).catch(() => []);
}

function resetAppState() {
  clearRefreshIntervals();
  clearClipboardTimers();
  state.loading = false;
  state.loadingMessage = "";
  state.error = "";
  state.info = "";
  state.flow = null;
  state.pin = "";
  clearAllFrontendSecrets();
  state.walletInfo = null;
  state.balances = {};
  state.sendLimits = {};
  state.assetDetail = "btc";
  state.swapAmount = "";
  state.swapPayAsset = "BTC";
  state.swapReceiveAsset = "ETH";
  state.assetRange = "1D";
  state.transactionFilter = "all";
  state.modal = null;
  state.sendForm = { assetKey: "btc", recipient: "", amount: "" };
  state.sendValidation = { pending: false, error: "", requestId: 0 };
  if (state.sendSuccessTimer) {
    clearTimeout(state.sendSuccessTimer);
    state.sendSuccessTimer = null;
  }
  clearRuntimeCaches();
  state.transactions = {};
  state.walletDataLoaded = false;
  state.walletDataLoading = false;
  state.tokenConfigLoaded = false;
  state.tokenConfig = [];
  state.sessionToken = null;
  state.settingsTab = "general";
  state.settingsPersisting = false;
  state.userMenuOpen = false;
  state.screenshotProtection = true;
  state.hideBalances = false;
  state.idleTimeoutMinutes = 5;
  state.revealSensitive = false;
  state.openDropdown = null;
  state.addWalletMode = false;
  state.addWalletName = "";
  state.wallets = [];
  state.activeWalletId = "Main Wallet";
  state.isLocked = false;
  state.signedResults = { btc: "", eth: "" };
  state.portfolioTotal = 0;
  state.intervalsStarted = false;
  setScreen(screens.startup);
}

function showAssetDetail(asset) {
  state.assetDetail = asset;
  state.transactionFilter = "all";
  void prefetchAssetRanges(asset, ["1D", "1W", "1M"]);
  void ensureAssetMarketData();
  setScreen(screens.assetDetail);
}

async function loadInitialWalletData({ deferCharts = true } = {}) {
  if (state.walletDataLoaded || state.walletDataLoading || !state.pin) {
    return;
  }

  state.walletDataLoading = true;
  const password = state.pin;
  const walletInfoPromise = state.walletInfo
    ? Promise.resolve(state.walletInfo)
    : invoke("get_addresses", { password }).then((walletInfo) => {
        state.walletInfo = walletInfo;
        render();
        return walletInfo;
      });

  const tasks = [
    refreshWalletManifest()
      .then(() => {
        state.activeWalletId = getActiveWalletName();
        render();
      }),
    fetchAndUpdatePrices().then(render),
    loadTxHistory().then(render),
    walletInfoPromise
      .then(() => fetchAndUpdateBalances())
      .then(render),
    invoke("get_pnl_summary", { password })
      .then((summary) => {
        state.pnlSummary = summary || [];
        render();
      })
      .catch(() => {}),
  ];

  await Promise.allSettled(tasks);
  state.walletDataLoaded = true;
  state.walletDataLoading = false;
  startRefreshIntervals();

  if (deferCharts) {
    setTimeout(() => {
      void prefetchVisibleCharts();
      void Promise.allSettled(
        getEnabledTokens()
          .slice(0, 4)
          .map((token) => prefetchAssetRanges(token.symbol, ["1D"]))
      );
    }, 600);
  }
}

function attachDashboardAssetListener() {
  if (state.screen !== screens.dashboard) {
    return;
  }

  const assetsList = document.getElementById("assets-list");
  if (!assetsList) {
    return;
  }

  assetsList.addEventListener("click", (event) => {
    const item = event.target.closest("[data-asset]");
    if (!item) {
      return;
    }
    showAssetDetail(item.dataset.asset);
  });
}

function attachUserMenuControls() {
  if (!state.userMenuOpen) {
    return;
  }

  if (!state.addWalletMode) {
    return;
  }

  const nameInput = document.getElementById("new-wallet-name-input");
  if (!nameInput) {
    return;
  }

  const createBtn = document.getElementById("create-wallet-btn");
  nameInput.focus();
  nameInput.value = state.addWalletName || "";
  nameInput.addEventListener("input", (event) => {
    state.addWalletName = event.target.value;
    if (createBtn) {
      const enabled = Boolean(event.target.value.trim());
      createBtn.disabled = !enabled;
      createBtn.className = `rounded-full py-2 text-xs font-semibold ${enabled ? "kinetic-gradient text-on-primary" : "bg-[#333333] text-on-surface opacity-50 cursor-not-allowed"}`;
    }
  });
}

function attachSettingsControls() {
  if (state.screen !== screens.settings) {
    return;
  }

  const idleSelect = document.getElementById("idle-timeout-select");
  if (idleSelect) {
    idleSelect.addEventListener("change", (event) => {
      state.idleTimeoutMinutes = Number(event.target.value || 0);
      lastInteractionAt = Date.now();
      persistAppSettingsInBackground();
    });
  }

  const customTokenInput = document.getElementById("custom-token-address-input");
  if (customTokenInput) {
    customTokenInput.addEventListener("input", (event) => {
      state.customTokenAddress = event.target.value;
    });
  }

  app.querySelectorAll("[data-rpc-setting]").forEach((input) => {
    input.addEventListener("change", async (event) => {
      state.customRpc = { ...state.customRpc, [input.dataset.rpcSetting]: event.target.value.trim() };
      persistAppSettingsInBackground();
    });
  });

  const proxyInput = document.getElementById("socks5-proxy-input");
  if (proxyInput) {
    proxyInput.addEventListener("change", async (event) => {
      state.socks5ProxyUrl = event.target.value.trim();
      persistAppSettingsInBackground();
    });
  }
}

function attachRestoreBackupControls() {
  const pinInput = document.getElementById("backup-pin-input");
  const passphraseInput = document.getElementById("backup-passphrase-input");
  if (passphraseInput) {
    passphraseInput.value = state.restorePassphrase || "";
    passphraseInput.addEventListener("input", (event) => {
      state.restorePassphrase = event.target.value;
    });
    passphraseInput.addEventListener("keydown", (event) => {
      if (event.key === "Enter") {
        event.preventDefault();
        document.getElementById("restore-backup-btn")?.click();
      }
    });
  }
  if (pinInput) {
    const restoreBtn = document.getElementById("restore-backup-btn");
    pinInput.focus();
    const updateRestoreButton = () => {
      const enabled = Boolean(state.restoreBackupPath && pinInput.value && !state.loading);
      if (!restoreBtn) {
        return;
      }
      restoreBtn.disabled = !enabled;
      restoreBtn.className = `w-full rounded-full px-6 py-3 font-headline text-sm font-extrabold tracking-wide text-on-primary-container shadow-lg shadow-primary/20 transition-all active:scale-[0.98] ${enabled ? "bg-gradient-to-br from-primary to-primary-container" : "bg-[#333333] opacity-50 cursor-not-allowed"}`;
    };
    pinInput.value = "";
    updateRestoreButton();
    pinInput.addEventListener("input", (event) => {
      void event;
      updateRestoreButton();
    });
    pinInput.addEventListener("keydown", (event) => {
      if (event.key === "Enter" && !restoreBtn?.disabled) {
        event.preventDefault();
        restoreBtn?.click();
      }
    });
  }
}

function attachRestoreScreenControls() {
  const passphraseInput = document.getElementById("restore-passphrase-input");
  if (passphraseInput) {
    passphraseInput.value = state.restorePassphrase || "";
    passphraseInput.addEventListener("input", (event) => {
      state.restorePassphrase = event.target.value;
    });
    passphraseInput.addEventListener("keydown", (event) => {
      if (event.key === "Enter") {
        event.preventDefault();
        document.getElementById("restore-wallet-btn")?.click();
      }
    });
  }

  const restoreBtn = document.getElementById("restore-wallet-btn");
  if (!restoreBtn) {
    return;
  }

  restoreBtn.addEventListener("click", async () => {
    if (state.restoreFlow === "phrase") {
      const words = [];
      for (let i = 1; i <= 24; i += 1) {
        const input = document.getElementById(`word-${i}`);
        words.push(input?.value?.trim() || "");
      }
      ephemeralSecrets.restoreMnemonic = words.join(" ").trim();
      state.flow = "import";
      setScreen(screens.pin);
    }
  });
}

function attachSendScreenControls() {
  const amountInput = document.getElementById("send-amount-screen-input");
  const recipientInput = document.getElementById("send-recipient-screen-input");
  if (!amountInput && !recipientInput) {
    return;
  }

  const reviewButton = document.getElementById("review-send-button");
  const usdValue = document.getElementById("send-usd-value");
  const meta = getSelectedSendMeta();
  const updateControls = () => {
    const enabled = isSendScreenValid();
    if (reviewButton) {
      reviewButton.disabled = !enabled;
      reviewButton.className = `mt-auto w-full rounded-full py-3 font-headline text-base font-extrabold transition-all ${enabled ? "kinetic-gradient text-on-primary active:scale-95" : "bg-[#333333] text-on-surface opacity-50 cursor-not-allowed"}`;
    }
    if (usdValue) {
      const amount = Number(state.sendForm.amount || 0);
      usdValue.textContent = maskedValue(formatUsd(amount > 0 ? getSendUsdValue() : 0));
    }
  };

  if (amountInput) {
    amountInput.focus();
    amountInput.value = state.sendForm.amount || "";
    amountInput.addEventListener("input", (event) => {
      state.sendForm.amount = event.target.value;
      updateControls();
    });
  }

  if (recipientInput) {
    recipientInput.value = state.sendForm.recipient || "";
    recipientInput.addEventListener("input", (event) => {
      state.sendForm.recipient = event.target.value;
      state.resolvedRecipient = null;
      void validateSendRecipient(meta.symbol, state.sendForm.recipient);
      updateControls();
    });
    recipientInput.addEventListener("blur", () => {
      void resolveSendNameIfNeeded(meta.symbol, state.sendForm.recipient);
    });
  }

  app.querySelectorAll("[data-fee-tier]").forEach((element) => {
    element.addEventListener("click", async () => {
      const family = getFeeFamily(meta.symbol);
      state.feePreferences[family].tier = element.dataset.feeTier;
      await refreshSendLimits(meta.symbol);
      render();
    });
  });

  const btcCustom = document.getElementById("btc-custom-fee-input");
  if (btcCustom) {
    btcCustom.addEventListener("input", async (event) => {
      state.feePreferences.BTC.customSatPerVb = event.target.value;
      await refreshSendLimits(meta.symbol);
      renderSendValidationState();
    });
  }

  const ethTip = document.getElementById("eth-custom-tip-input");
  const ethCap = document.getElementById("eth-custom-cap-input");
  [ethTip, ethCap].forEach((input) => {
    if (!input) return;
    input.addEventListener("input", async () => {
      state.feePreferences.ETH.customTipGwei = ethTip?.value || "";
      state.feePreferences.ETH.customCapGwei = ethCap?.value || "";
      await refreshSendLimits(meta.symbol);
      renderSendValidationState();
    });
  });

  const solCustom = document.getElementById("sol-custom-fee-input");
  if (solCustom) {
    solCustom.addEventListener("input", async (event) => {
      state.feePreferences.SOL.customMicrolamports = event.target.value;
      await refreshSendLimits(meta.symbol);
      renderSendValidationState();
    });
  }
}

function attachDropdownOverlayControls() {
  if (!dropdownOverlay) {
    return;
  }
}

function attachVerifyPasswordControls() {
  if (state.modal?.type !== "verifyPassword") {
    return;
  }

  const input = document.getElementById("verify-password-input");
  if (!input) {
    return;
  }
  input.focus();
  input.addEventListener("input", (event) => {
    if (state.modal?.type === "verifyPassword") {
      state.modal.password = event.target.value;
    }
  });
  input.addEventListener("keydown", (event) => {
    if (event.key === "Enter") {
      event.preventDefault();
      void submitVerifyPasswordModal();
    }
  });
}

function attachChangePasswordControls() {
  if (state.modal?.type !== "changePassword") {
    return;
  }

  const newInput = document.getElementById("change-password-new-input");
  const confirmInput = document.getElementById("change-password-confirm-input");
  if (!newInput || !confirmInput) {
    return;
  }
  newInput.focus();
  [newInput, confirmInput].forEach((input) => {
    input.addEventListener("keydown", (event) => {
      if (event.key === "Enter") {
        event.preventDefault();
        void handleAction("submit-change-password");
      }
    });
  });
}

function attachLockPinControls() {
  const lockPinInput = document.getElementById("lock-pin-input");
  if (!lockPinInput) {
    return;
  }

  const unlockBtn = document.getElementById("pin-continue-btn");
  lockPinInput.focus();
  lockPinInput.value = state.pin || "";
  lockPinInput.addEventListener("input", (event) => {
    updatePinScreenValue(event.target.value, unlockBtn);
  });
  lockPinInput.addEventListener("keydown", (event) => {
    if (event.key === "Enter" && state.pin.length >= 6) {
      event.preventDefault();
      void handlePinContinue();
    }
  });
}

function attachPinInputControls() {
  const pinInput = document.getElementById("pin-password-input");
  if (!pinInput) {
    return;
  }

  const passphraseInput = document.getElementById("create-passphrase-input");
  if (passphraseInput) {
    passphraseInput.value = state.createPassphrase || "";
    passphraseInput.addEventListener("input", (event) => {
      state.createPassphrase = event.target.value;
    });
  }

  const continueBtn = document.getElementById("pin-continue-btn");
  pinInput.focus();
  pinInput.value = state.pin || "";
  pinInput.addEventListener("input", (event) => {
    updatePinScreenValue(event.target.value, continueBtn);
  });
  pinInput.addEventListener("keydown", (event) => {
    if (event.key === "Enter" && state.pin.length >= 6) {
      event.preventDefault();
      void handlePinContinue();
    }
  });
}

function updatePinScreenValue(value, button) {
  state.pin = String(value ?? "").slice(0, 20);
  if (button) {
    const enabled = state.pin.length >= 6;
    button.disabled = !enabled;
    button.className = `w-full rounded-full px-6 py-3 font-headline text-sm font-extrabold tracking-wide text-on-primary-container shadow-lg shadow-primary/20 transition-all active:scale-[0.98] ${enabled ? "bg-gradient-to-br from-primary to-primary-container" : "bg-[#333333] opacity-50 cursor-not-allowed"}`;
  }
  const strength = getPinStrength(state.pin);
  const fill = document.getElementById("pin-strength-fill");
  if (fill) {
    fill.style.width = `${strength.percentage}%`;
  }
  const label = document.getElementById("pin-strength-label");
  if (label) {
    label.textContent = strength.label;
    label.className = `mt-2 text-right text-[11px] ${strength.labelClass}`;
  }
}

function attachPinContinueControls() {
  const continueButton = document.getElementById("pin-continue-btn");
  if (!continueButton) {
    return;
  }

  continueButton.addEventListener("click", () => {
    void handlePinContinue();
  });
}

function renderStatus() {
  return renderStatusComponent();
}

  function renderScreen() {
    switch (state.screen) {
      case screens.startup:
        return renderStartup();
      case screens.pin:
      return renderPin();
    case screens.recovery:
      return renderRecovery();
    case screens.restore:
      return renderRestore();
    case screens.dashboard:
      return renderDashboard();
      case screens.manageTokens:
        return renderManageTokens();
      case screens.addressBook:
        return renderAddressBook();
      case screens.assetDetail:
        return renderAssetDetail();
      case screens.sendSelect:
        return renderSendSelect();
      case screens.sendForm:
        return renderSendForm();
      case screens.sendReview:
        return renderSendReview();
      case screens.sendSuccess:
        return renderSendSuccess();
      case screens.swap:
        return renderSwap();
      case screens.settings:
        return renderSettings();
      default:
        return "";
    }
}

function renderStartup() {
  return renderStartupScreen({ state });
}

function renderPin() {
  return renderPinScreen({
    escapeHtml,
    getPinStrength,
    privateInputAttributes: PRIVATE_INPUT_ATTRIBUTES,
    renderBackButton,
    state,
  });
}

function renderRecovery() {
  return renderRecoveryScreen({
    ephemeralSecrets,
    escapeHtml,
    renderBackButton,
    sensitiveBlurClass,
    state,
  });
}

function renderRestore() {
  return renderRestoreScreen({
    escapeHtml,
    privateInputAttributes: PRIVATE_INPUT_ATTRIBUTES,
    state,
  });
}

function renderDashboard() {
  return renderDashboardScreen({
    computePortfolioTotal,
    defaultTokenOrder: DEFAULT_TOKEN_ORDER,
    escapeHtml,
    formatAssetBalance,
    formatUsd,
    getAssetBalance,
    getEnabledTokens,
    maskedValue,
    renderAssetCard,
    renderUserMenu,
    state,
  });
}

function renderManageTokens() {
  return renderManageTokensScreen({
    escapeHtml,
    getAllTokens,
    getConfiguredTokens,
    privateInputAttributes: PRIVATE_INPUT_ATTRIBUTES,
    renderAssetLogo,
    state,
  });
}

function renderUserMenu() {
  return renderWalletList({
    escapeHtml,
    privateInputAttributes: PRIVATE_INPUT_ATTRIBUTES,
    state,
  });
}

function renderSettings() {
  return renderSettingsPanel({
    escapeHtml,
    getAllTokens,
    getConfiguredTokens,
    idleTimeoutOptions: IDLE_TIMEOUT_OPTIONS,
    privateInputAttributes: PRIVATE_INPUT_ATTRIBUTES,
    renderAssetLogo,
    state,
  });
}
function renderAssetCard(key, title, subtitle, value, change) {
  return renderAssetCardComponent({
    change,
    escapeHtml,
    key,
    renderAssetLogo,
    subtitle,
    title,
    value,
  });
}

function renderAssetDetail() {
  return renderAssetDetailScreen({
    buildChartSvg,
    escapeHtml,
    formatChartTimestamp,
    formatTransactionAmount,
    formatUsd,
    getAssetMeta,
    getDisplayedChartPoint,
    getTransactionsForSymbol,
    isTransactionPending,
    isTransferSupported,
    renderAssetLogo,
    renderBackButton,
    renderTxHistory,
    state,
  });
    }

function renderSendSelect() {
  return renderSendSelectComponent({
    escapeHtml,
    formatAssetBalance,
    formatUsd,
    getAssetBalance,
    getEnabledTokens,
    isTransferSupported,
    maskedValue,
    renderAssetLogo,
    renderBackButton,
    state,
  });
}

function renderSendForm() {
  return renderSendFormComponent({
    escapeHtml,
    formatUsd,
    getSelectedSendMeta,
    getSendUsdValue,
    isSendScreenValid,
    maskedValue,
    privateInputAttributes: PRIVATE_INPUT_ATTRIBUTES,
    renderAssetLogo,
    renderBackButton,
    renderFeeTierSelector,
    renderSendReserveHint,
    state,
  });
}

function renderSendReview() {
  return renderSendReviewComponent({
    escapeHtml,
    formatUsd,
    getNetworkLabel,
    getPendingSendFeeParts,
    getSelectedSendMeta,
    getSendUsdValue,
    maskedValue,
    renderAssetLogo,
    renderBackButton,
    state,
  });
}

function renderSendSuccess() {
  return renderSendSuccessComponent({
    escapeHtml,
    formatCompactAddress,
    getSelectedSendMeta,
    getTransactionExplorerUrl,
    getTransactionsForSymbol,
  });
}

function renderModal() {
  if (!state.modal) {
    return "";
  }

  if (state.modal.type === "verifyPassword") {
    return `
      <div class="fixed inset-0 z-[60] flex items-center justify-center bg-black/70 px-4">
        <div class="relative w-full max-w-[385px] rounded-[1.5rem] bg-surface-container p-4">
          <button class="absolute right-4 top-4 flex h-8 w-8 items-center justify-center rounded-full bg-surface-container-highest text-on-surface-variant" data-action="close-modal" aria-label="Close">
            <span class="material-symbols-outlined text-[18px]">close</span>
          </button>
          <div class="pt-6 text-center">
            <div class="mx-auto flex h-12 w-12 items-center justify-center rounded-full bg-surface-container-highest text-primary">
              <span class="material-symbols-outlined">lock</span>
            </div>
            <h3 class="mt-4 font-headline text-lg font-semibold text-on-surface">Verify PIN</h3>
            <p class="mt-2 text-xs leading-5 text-on-surface-variant">Confirm your PIN before revealing or exporting sensitive wallet material.</p>
          </div>
          <input id="verify-password-input" class="mt-5 w-full rounded-xl border border-outline-variant bg-surface-container-high px-4 py-3 text-center text-sm text-on-surface outline-none focus:border-primary/60" type="password" placeholder="Enter PIN" ${PRIVATE_INPUT_ATTRIBUTES} />
          ${state.modal.error ? `<div class="mt-3 text-center text-xs text-error">${escapeHtml(state.modal.error)}</div>` : ""}
          <button class="mt-5 w-full rounded-full ${state.modal.loading ? "bg-[#333333] text-on-surface opacity-60" : "kinetic-gradient text-on-primary"} py-3 font-headline text-sm font-bold" data-action="verify-password-submit" ${state.modal.loading ? "disabled" : ""}>
            ${state.modal.loading ? "Verifying..." : "Continue"}
          </button>
        </div>
      </div>
    `;
  }

  if (state.modal.type === "changePassword") {
    return `
      <div class="fixed inset-0 z-[60] flex items-center justify-center bg-black/70 px-4">
        <div class="relative w-full max-w-[385px] rounded-[1.5rem] bg-surface-container p-4">
          <button class="absolute right-4 top-4 flex h-8 w-8 items-center justify-center rounded-full bg-surface-container-highest text-on-surface-variant" data-action="close-modal" aria-label="Close">
            <span class="material-symbols-outlined text-[18px]">close</span>
          </button>
          <div class="pt-6 text-center">
            <div class="mx-auto flex h-12 w-12 items-center justify-center rounded-full bg-surface-container-highest text-primary">
              <span class="material-symbols-outlined">password</span>
            </div>
            <h3 class="mt-4 font-headline text-lg font-semibold text-on-surface">Change Password</h3>
            <p class="mt-2 text-xs leading-5 text-on-surface-variant">Choose a new wallet password. Existing encrypted wallet data will be re-encrypted.</p>
          </div>
          <div class="mt-5 space-y-3">
            <input id="change-password-new-input" class="w-full rounded-xl border border-outline-variant bg-surface-container-high px-4 py-3 text-center text-sm text-on-surface outline-none focus:border-primary/60" type="password" placeholder="New password" ${PRIVATE_INPUT_ATTRIBUTES} />
            <input id="change-password-confirm-input" class="w-full rounded-xl border border-outline-variant bg-surface-container-high px-4 py-3 text-center text-sm text-on-surface outline-none focus:border-primary/60" type="password" placeholder="Confirm new password" ${PRIVATE_INPUT_ATTRIBUTES} />
          </div>
          ${state.modal.error ? `<div class="mt-3 text-center text-xs text-error">${escapeHtml(state.modal.error)}</div>` : ""}
          <button class="mt-5 w-full rounded-full ${state.modal.loading ? "bg-[#333333] text-on-surface opacity-60" : "kinetic-gradient text-on-primary"} py-3 font-headline text-sm font-bold" data-action="submit-change-password" ${state.modal.loading ? "disabled" : ""}>
            ${state.modal.loading ? "Changing..." : "Change Password"}
          </button>
        </div>
      </div>
    `;
  }

  if (state.modal.type === "transaction") {
    return renderTxDetail({
      escapeHtml,
      formatTransactionAmount,
      formatTransactionDate,
      formatTransactionFeeLabel,
      getTransactionExplorerUrl,
      getTransactionsForSymbol,
      renderBackButton,
      state,
    });
  }

  if (state.modal.type === "utxoSelector") {
    const selectedKeys = new Set(state.selectedUtxos.map((utxo) => `${utxo.txid}:${utxo.vout}`));
    const totalSat = state.selectedUtxos.reduce((sum, utxo) => sum + Number(utxo.value || 0), 0);
    return `
      <div class="fixed inset-0 z-[60] flex items-center justify-center bg-black/70 px-4">
        <div class="relative flex max-h-[86vh] w-full max-w-[385px] flex-col rounded-[1.5rem] bg-surface-container p-4">
          <button class="absolute right-4 top-4 flex h-8 w-8 items-center justify-center rounded-full bg-surface-container-highest text-on-surface-variant" data-action="close-modal" aria-label="Close">
            <span class="material-symbols-outlined text-[18px]">close</span>
          </button>
          <h3 class="font-headline text-lg font-semibold text-on-surface">Coin Control</h3>
          <div class="mt-1 text-xs text-on-surface-variant">Selected: ${(totalSat / 100_000_000).toFixed(8)} BTC</div>
          <div class="mt-4 min-h-0 flex-1 overflow-y-auto space-y-2">
            ${state.utxos.length ? state.utxos.map((utxo) => {
              const key = `${utxo.txid}:${utxo.vout}`;
              return `
                <button class="w-full rounded-xl bg-surface-container-high px-3 py-3 text-left" data-action="toggle-utxo" data-utxo-key="${escapeHtml(key)}">
                  <div class="flex items-center justify-between gap-3">
                    <span class="font-mono text-[11px] text-on-surface">${escapeHtml(formatCompactAddress(utxo.txid))}:${utxo.vout}</span>
                    <span class="material-symbols-outlined text-primary">${selectedKeys.has(key) ? "check_circle" : "radio_button_unchecked"}</span>
                  </div>
                  <div class="mt-2 flex items-center justify-between text-xs text-on-surface-variant">
                    <span>${(Number(utxo.value || 0) / 100_000_000).toFixed(8)} BTC</span>
                    <span>${Number(utxo.confirmations || 0)} confirmations</span>
                  </div>
                  ${utxo.label ? `<div class="mt-2 text-xs text-primary">${escapeHtml(utxo.label)}</div>` : ""}
                </button>
              `;
            }).join("") : `<div class="rounded-xl bg-surface-container-high px-3 py-6 text-center text-xs text-on-surface-variant">No BTC UTXOs found.</div>`}
          </div>
          <button class="mt-4 w-full rounded-full kinetic-gradient py-3 font-headline text-sm font-bold text-on-primary" data-action="close-modal">Done</button>
        </div>
      </div>
    `;
  }

  if (state.modal.type === "cpfpConfirm") {
    const draft = state.cpfpDraft || {};
    const targetRate = Math.max(Number(draft.targetFeeRateSatPerVb || 0), 1);
    const childVbytes = Number(draft.childVbytes || 111);
    const childFeeSat = Math.ceil(targetRate * childVbytes);
    const childInput = draft.childInput || `${draft.parentTxid || ""}:change`;
    const totalCostBtc = childFeeSat / 100_000_000;
    return `
      <div class="fixed inset-0 z-[60] flex items-center justify-center bg-black/70 px-4">
        <div class="relative w-full max-w-[385px] rounded-[1.5rem] bg-surface-container p-4">
          <button class="absolute right-4 top-4 flex h-8 w-8 items-center justify-center rounded-full bg-surface-container-highest text-on-surface-variant" data-action="close-modal" aria-label="Close">
            <span class="material-symbols-outlined text-[18px]">close</span>
          </button>
          <div class="pt-5 text-center">
            <div class="mx-auto flex h-12 w-12 items-center justify-center rounded-full bg-primary/15 text-primary">
              <span class="material-symbols-outlined">speed</span>
            </div>
            <h3 class="mt-4 font-headline text-lg font-semibold text-on-surface">Speed Up Transaction</h3>
            <p class="mt-2 text-xs leading-5 text-on-surface-variant">Broadcast a child transaction that pays for the pending parent package.</p>
          </div>
          <div class="mt-5 space-y-3 rounded-[1.25rem] bg-surface-container-high p-4">
            <div class="flex items-start justify-between gap-3 text-sm">
              <span class="text-on-surface-variant">Parent TXID</span>
              <span class="max-w-[190px] text-right font-mono text-[12px] text-on-surface">${escapeHtml(formatCompactAddress(draft.parentTxid || ""))}</span>
            </div>
            <div class="flex items-start justify-between gap-3 text-sm">
              <span class="text-on-surface-variant">Child Input UTXO</span>
              <span class="max-w-[190px] break-all text-right font-mono text-[12px] leading-5 text-on-surface">${escapeHtml(childInput)}</span>
            </div>
            <div class="flex items-start justify-between gap-3 text-sm">
              <span class="text-on-surface-variant">Child Fee</span>
              <span class="text-right text-on-surface">${childFeeSat.toLocaleString()} sats</span>
            </div>
            <div class="flex items-start justify-between gap-3 text-sm">
              <span class="text-on-surface-variant">Package Fee Rate</span>
              <span class="text-right text-on-surface">${targetRate.toFixed(1).replace(/\.0$/, "")} sat/vB</span>
            </div>
            <div class="flex items-start justify-between gap-3 text-sm">
              <span class="text-on-surface-variant">Total Cost</span>
              <span class="text-right text-on-surface">${totalCostBtc.toFixed(8)} BTC</span>
            </div>
          </div>
          <div class="mt-4 grid grid-cols-2 gap-3">
            <button class="rounded-full bg-surface-container-highest py-3 font-headline text-sm font-bold text-on-surface" data-action="close-modal">Cancel</button>
            <button class="rounded-full kinetic-gradient py-3 font-headline text-sm font-bold text-on-primary active:scale-95" data-action="confirm-cpfp-btc">Confirm & Broadcast</button>
          </div>
        </div>
      </div>
    `;
  }

  const meta = getAssetMeta(state.modal.assetKey);

  if (state.modal.type === "send") {
    const maxBalance = getSendableBalance(meta.symbol);
    const amount = Number(state.sendForm.amount);
    const sendEnabled = state.sendForm.recipient.trim() !== "" && Number.isFinite(amount) && amount > 0 && amount <= maxBalance;
    const confirmationEnabled = state.modal.phase === "confirm";
    const usdValue = formatUsd(amount || 0);
    const warningLabel = String(meta.symbol ?? "") + " transactions can't be reversed";
    const fee = getPendingSendFeeParts(meta.symbol);
    const networkLabel = getNetworkLabel(meta.symbol);

    if (state.modal.phase === "confirm") {
      return `
        <div class="fixed inset-0 z-[60] flex items-center justify-center bg-black/70 px-4">
          <div class="relative w-full max-w-[385px] rounded-[1.5rem] bg-surface-container p-4">
            ${renderBackButton("modal-back")}
            <button class="text-xs text-on-surface-variant" data-action="close-modal">Cancel</button>
            <div class="mt-4 text-center">
              <div class="text-xs text-on-surface-variant">Sending</div>
              <div class="mt-2 font-headline text-3xl font-extrabold text-on-surface">${escapeHtml(state.sendForm.amount)} ${escapeHtml(meta.symbol)}</div>
              <div class="mt-1 text-sm text-on-surface-variant">${usdValue}</div>
            </div>
            <div class="mt-5 space-y-3 rounded-[1.25rem] bg-surface-container-high p-4">
              <div class="flex items-start justify-between gap-3 text-sm">
                <span class="text-on-surface-variant">Network Fee</span>
                <span class="text-right text-on-surface">
                  <span class="block">${escapeHtml(fee.label)}</span>
                  ${fee.fiatLabel ? `<span class="mt-1 block text-xs text-on-surface-variant">${escapeHtml(fee.fiatLabel)}</span>` : ""}
                </span>
              </div>
              <div class="flex items-start justify-between gap-3 text-sm">
                <span class="text-on-surface-variant">Network</span>
                <span class="max-w-[200px] text-right text-on-surface">${escapeHtml(networkLabel)}</span>
              </div>
              <div class="flex items-start justify-between gap-3 text-sm">
                <span class="text-on-surface-variant">Address</span>
                <span class="max-w-[200px] break-all text-right font-mono text-[12px] leading-5 text-on-surface">${escapeHtml(state.resolvedRecipient ? `${state.resolvedRecipient.name} (${state.resolvedRecipient.address})` : state.sendForm.recipient)}</span>
              </div>
            </div>
            <div class="mt-4 rounded-[1.1rem] border border-error/20 bg-error/10 px-4 py-3 text-sm text-error">
              ${escapeHtml(warningLabel)}
            </div>
            <button class="kinetic-gradient mt-5 w-full rounded-full py-3 font-headline text-base font-extrabold text-on-primary ${confirmationEnabled ? "active:scale-95" : ""}" data-action="slide-send">
              Slide to Send
            </button>
          </div>
        </div>
      `;
    }

    return `
      <div class="fixed inset-0 z-[60] flex items-center justify-center bg-black/70 px-4">
        <div class="relative w-full max-w-[385px] rounded-[1.5rem] bg-surface-container p-4">
          ${renderBackButton("modal-back")}
          <div class="flex items-center gap-3 pl-8">
            ${renderAssetLogo(meta.key, 32)}
            <h3 class="font-headline text-lg font-extrabold text-on-surface">Send ${escapeHtml(meta.title)}</h3>
          </div>
          <div id="send-modal-form" class="mt-4 space-y-3" data-send-symbol="${escapeHtml(meta.symbol)}">
            <input class="w-full rounded-xl bg-surface-container-high px-4 py-3 text-sm text-on-surface outline-none" placeholder="Recipient Address" value="${escapeHtml(state.sendForm.recipient)}" data-send-recipient ${PRIVATE_INPUT_ATTRIBUTES} />
            <input class="w-full rounded-xl bg-surface-container-high px-4 py-3 text-sm text-on-surface outline-none" type="number" min="0" step="any" placeholder="Amount" value="${escapeHtml(state.sendForm.amount)}" data-send-amount ${PRIVATE_INPUT_ATTRIBUTES} />
            <div class="text-[11px] text-on-surface-variant">Max: ${escapeHtml(getSendLimitLabel(meta.symbol))}</div>
            ${renderSendReserveHint(meta.symbol)}
          </div>
          <div class="mt-4 grid grid-cols-2 gap-3">
            <button class="rounded-full bg-surface-container-highest py-3 font-headline text-sm font-bold text-on-surface" data-action="close-modal">Cancel</button>
            <button id="send-confirm-button" class="rounded-full py-3 font-headline text-sm font-bold ${sendEnabled ? "kinetic-gradient text-on-primary active:scale-95" : "bg-[#333333] text-on-surface opacity-50 cursor-not-allowed"}" data-action="confirm-send" ${sendEnabled ? "" : "disabled"}>Send</button>
          </div>
        </div>
      </div>
    `;
  }

  return renderReceiveScreen({
    escapeHtml,
    getAssetMeta,
    renderAssetLogo,
    renderBackButton,
    sensitiveBlurClass,
    state,
  });
}

function isSendFormValid(symbol) {
  const upperSymbol = String(symbol || "").toUpperCase();
  const amount = Number(state.sendForm.amount);
  if (state.sendForm.recipient.trim() === "" || !Number.isFinite(amount) || amount <= 0) {
    return false;
  }
  if (needsEthAddressValidation(upperSymbol) && !state.resolvedRecipient && (state.sendValidation.pending || state.sendValidation.error)) {
    return false;
  }

  const limits = getCachedSendLimit(upperSymbol);
  if (!limits) {
    return amount <= getAssetBalance(upperSymbol);
  }

  const decimals = Number(limits.decimals || getAssetDecimals(upperSymbol));
  const amountSmallest = decimalToScaledBigInt(state.sendForm.amount, decimals);
  if (amountSmallest === null) {
    return false;
  }

  return amountSmallest <= BigInt(limits.maxSpendableSmallest || "0");
}

function updateSendModalControls() {
  if (!(state.modal?.type === "send" && state.modal?.phase === "form")) {
    return;
  }

  const form = document.getElementById("send-modal-form");
  const confirmButton = document.getElementById("send-confirm-button");
  const symbol = form?.dataset.sendSymbol;
  if (!form || !confirmButton || !symbol) {
    return;
  }

  const enabled = isSendFormValid(symbol);
  confirmButton.disabled = !enabled;
  confirmButton.className = `rounded-full py-3 font-headline text-sm font-bold ${enabled ? "kinetic-gradient text-on-primary active:scale-95" : "bg-[#333333] text-on-surface opacity-50 cursor-not-allowed"}`;
}

function renderSwap() {
  return renderSwapScreen({
    ensureSwapAssetsValid,
    escapeHtml,
    formatAssetBalance,
    formatCompactAddress,
    getAssetBalance,
    getAssetMeta,
    getSwapQuote,
    getSwapStatusTone,
    getSwapTargetAddress,
    privateInputAttributes: PRIVATE_INPUT_ATTRIBUTES,
    renderAssetLogo,
    renderBackButton,
    state,
  });
}
function renderBottomNav() {
  return renderBottomNavComponent({ getActiveBottomNavTab, screens, state });
}

function bindEvents() {
  app.querySelectorAll("[data-action]").forEach((element) => {
    element.addEventListener("click", (event) => {
      event.stopPropagation();
      handleAction(element.dataset.action, element);
    });
  });

      app.querySelectorAll("[data-swap-amount]").forEach((element) => {
        element.addEventListener("input", (event) => {
          state.swapAmount = event.target.value;
          if (!(Number(state.swapAmount || 0) > 0)) {
            state.swapReceiveAmount = "0.00";
            state.swapQuote = null;
            state.swapQuoteError = "";
          }
          updateSwapScreenUI();
          scheduleSwapQuoteRefresh();
        });
      });

    app.querySelectorAll("[data-send-asset]").forEach((element) => {
      element.addEventListener("click", async () => {
        state.sendForm = {
          assetKey: element.dataset.sendAsset,
          recipient: "",
          amount: "",
        };
        state.sendValidation = { pending: false, error: "", requestId: state.sendValidation.requestId + 1 };
        await ensureFeeTiers(element.dataset.sendAsset);
        await loadAddressBook();
        await refreshSendLimits(element.dataset.sendAsset);
        setScreen(screens.sendForm);
      });
    });

    app.querySelectorAll("[data-swap-dropdown-trigger]").forEach((element) => {
      element.addEventListener("click", () => {
        const type = element.dataset.swapDropdownTrigger;
        if (state.openDropdown?.type === type) {
          closeDropdown();
          return;
        }
        openDropdown(type, element);
      });
    });

  app.querySelectorAll("[data-chart-range]").forEach((element) => {
    element.addEventListener("click", () => {
      if (state.assetRange === element.dataset.chartRange) {
        return;
      }
      state.assetRange = element.dataset.chartRange;
      state.chartCursor = null;
      render();

      if (state.chartFetchTimer) {
        clearTimeout(state.chartFetchTimer);
      }

      state.chartFetchTimer = setTimeout(() => {
        void ensureAssetMarketData(true);
        state.chartFetchTimer = null;
      }, 500);
    });
  });

  app.querySelectorAll("[data-send-recipient]").forEach((element) => {
    element.addEventListener("input", (event) => {
      state.sendForm.recipient = event.target.value;
      state.resolvedRecipient = null;
      updateSendModalControls();
    });
    element.addEventListener("blur", () => {
      void resolveSendNameIfNeeded(getSelectedSendMeta().symbol, state.sendForm.recipient);
    });
  });

  app.querySelectorAll("[data-send-amount]").forEach((element) => {
    element.addEventListener("input", (event) => {
      state.sendForm.amount = event.target.value;
      updateSendModalControls();
    });
  });

  app.querySelectorAll("[data-chart-hover]").forEach((element) => {
    const updateCursor = (clientX) => {
      const prices = state.marketData[state.assetDetail].chart[state.assetRange] ?? [];
      if (prices.length < 2) {
        return;
      }
      const svgElement = element.querySelector("svg");
      const rect = (svgElement ?? element).getBoundingClientRect();
      const x = clientX - rect.left;
      const ratio = Math.min(1, Math.max(0, x / rect.width));
      const index = Math.min(prices.length - 1, Math.max(0, Math.round(ratio * (prices.length - 1))));
      const svgWidth = 600;
      const svgX = Math.min(svgWidth, Math.max(0, ratio * svgWidth));
      state.chartCursor = { index, svgX };
      render();
    };

    element.addEventListener("mousemove", (event) => updateCursor(event.clientX));
    element.addEventListener("touchmove", (event) => {
      updateCursor(event.touches[0].clientX);
    }, { passive: true });
    element.addEventListener("mouseleave", () => {
      state.chartCursor = null;
      render();
    });
    element.addEventListener("touchend", () => {
      state.chartCursor = null;
      render();
    });
  });

  app.querySelectorAll("[data-wallet-select]").forEach((element) => {
    element.addEventListener("click", () => {
      const walletName = element.dataset.walletSelect;
      if (!walletName || walletName === state.activeWalletId) {
        return;
      }

      const wallet = state.wallets.find((entry) => entry.name === walletName);
      if (!wallet) {
        return;
      }

      state.activeWalletId = walletName;
        state.walletInfo = {
          btcAddress: wallet.btcAddress,
          ethAddress: wallet.ethAddress,
          solAddress: wallet.solAddress,
          ltcAddress: wallet.ltcAddress,
          xmrAddress: wallet.xmrAddress,
        };
        state.userMenuOpen = false;
        void loadBalances().then(() => render()).catch(() => {});
        render();

      void invoke("switch_wallet", { walletName, password: state.pin }).catch(() => {});
    });
  });

  app.querySelectorAll("[data-token-symbol]").forEach((element) => {
    element.addEventListener("click", () => {
      toggleTokenEnabled(element.dataset.tokenSymbol);
      persistAppSettingsInBackground();
      render();
    });
  });

  app.querySelectorAll("[data-tx-index]").forEach((element) => {
    element.addEventListener("click", () => {
      state.modal = {
        type: "transaction",
        symbol: element.dataset.txSymbol,
        index: Number(element.dataset.txIndex),
      };
      render();
    });
  });
}

async function handlePinContinue() {
  await submitPinFlow();
}

async function handleAction(action, target = null) {
  state.error = "";
  state.info = "";

  switch (action) {
    case "back":
      setScreen(getBackTarget(), { trackPrevious: false });
      return;
    case "modal-back": {
      const target = getBackTarget();
      state.modal = null;
      setScreen(target, { trackPrevious: false, force: true });
      return;
    }
    case "start-create":
      state.flow = "create";
      state.isLocked = false;
      state.pin = "";
      clearAllFrontendSecrets();
      setScreen(screens.pin);
      return;
      case "start-import":
        state.flow = "import";
        state.isLocked = false;
        clearAllFrontendSecrets();
        setScreen(screens.restore);
        return;
      case "select-btc-segwit":
        state.createBtcAddressType = "segwit";
        render();
        return;
      case "select-btc-taproot":
        state.createBtcAddressType = "taproot";
        render();
        return;
      case "select-btc-legacy":
        state.createBtcAddressType = "legacy";
        render();
        return;
      case "toggle-coin-control":
        state.coinControlEnabled = !state.coinControlEnabled;
        if (!state.coinControlEnabled) {
          state.selectedUtxos = [];
        }
        render();
        return;
      case "open-utxo-selector":
        state.modal = { type: "utxoSelector" };
        try {
          state.utxos = await invoke("get_utxos", { password: state.pin });
        } catch (error) {
          showError(error.toString());
        }
        render();
        return;
      case "toggle-utxo": {
        const key = target?.dataset?.utxoKey;
        const [txid, voutText] = String(key || "").split(":");
        const utxo = state.utxos.find((entry) => entry.txid === txid && Number(entry.vout) === Number(voutText));
        if (utxo) {
          const exists = state.selectedUtxos.some((entry) => entry.txid === utxo.txid && Number(entry.vout) === Number(utxo.vout));
          state.selectedUtxos = exists
            ? state.selectedUtxos.filter((entry) => !(entry.txid === utxo.txid && Number(entry.vout) === Number(utxo.vout)))
            : [...state.selectedUtxos, utxo];
        }
        render();
        return;
      }
      case "toggle-user-menu":
        state.userMenuOpen = !state.userMenuOpen;
        state.addWalletMode = false;
        state.addWalletName = "";
        render();
        return;
      case "settings-tab":
        state.settingsTab = target?.dataset?.settingsTab || "general";
        render();
        return;
      case "open-change-password":
        requirePassword(async (currentPassword) => {
          state.modal = {
            type: "changePassword",
            currentPassword,
            error: "",
            loading: false,
          };
          render();
        });
        return;
    case "import-watch-only-wallet": {
        const xpub = window.prompt("Watch-only xpub/zpub/taproot xpub", "") || "";
        if (!xpub.trim()) return;
        const label = window.prompt("Wallet label", "Watch-Only Wallet") || "Watch-Only Wallet";
        try {
          await invoke("import_watch_only_wallet", { xpub, label, password: state.pin });
          await refreshWalletManifest();
          state.userMenuOpen = false;
          showToast("Watch-only wallet imported.");
          render();
        } catch (error) {
          showToast(error?.message || String(error));
        }
        return;
      }
      case "generate-shamir-shares": {
        const threshold = Number(document.getElementById("shamir-threshold-input")?.value || state.shamirThreshold);
        const totalShares = Number(document.getElementById("shamir-total-input")?.value || state.shamirTotalShares);
        requirePassword(async () => {
          try {
            state.shamirThreshold = threshold;
            state.shamirTotalShares = totalShares;
            state.shamirShares = await invoke("generate_slip39_shares", {
              threshold,
              totalShares,
              sessionToken: requireSessionToken(),
            });
            showToast("Shamir shares generated.");
            render();
          } catch (error) {
            showToast(error?.message || String(error));
          }
        });
        return;
      }
      case "copy-shamir-share": {
        const index = Number(target?.dataset?.shareIndex ?? -1);
        const share = state.shamirShares[index];
        if (share) {
          await copyWithAutoClear(share, `Shamir share ${index + 1}`);
        }
        return;
      }
      case "toggle-screenshot-protection":
        state.screenshotProtection = !state.screenshotProtection;
        state.revealSensitive = false;
          await syncScreenProtection();
          persistAppSettingsInBackground();
          render();
          return;
      case "toggle-hide-balances":
        state.hideBalances = !state.hideBalances;
          persistAppSettingsInBackground();
          render();
          return;
      case "toggle-reveal-sensitive":
        state.revealSensitive = !state.revealSensitive;
        render();
        return;
      case "close-swap-dropdown":
        state.openDropdown = null;
        render();
        return;
      case "close-user-menu":
        state.userMenuOpen = false;
        state.addWalletMode = false;
      state.addWalletName = "";
      render();
      return;
    case "start-add-wallet":
      state.addWalletMode = true;
      render();
      return;
    case "cancel-add-wallet":
      state.addWalletMode = false;
      state.addWalletName = "";
      render();
      return;
    case "create-sub-wallet":
      if (!state.pin || !state.addWalletName.trim()) {
        return;
      }
        await withLoading(async () => {
          const walletName = state.addWalletName.trim();
          const created = await invoke("create_wallet", { password: state.pin, walletName, addressType: state.createBtcAddressType });
          try { await invoke("clear_pending_mnemonic"); } catch (_) {}
          state.walletInfo = {
            btcAddress: created.btcAddress,
            ethAddress: created.ethAddress,
            solAddress: created.solAddress,
            ltcAddress: created.ltcAddress,
            xmrAddress: created.xmrAddress,
          };
            state.activeWalletId = walletName;
            await refreshWalletManifest();
            await loadBalances();
            await loadTxHistory();
            startRefreshIntervals();
          });
      state.addWalletMode = false;
      state.addWalletName = "";
      state.userMenuOpen = false;
      showToast("New wallet created.");
      render();
      return;
    case "export-transactions-csv": {
      if (!state.pin) {
        return;
      }
      const csv = await invoke("export_transactions_csv", { password: state.pin });
      const blob = new Blob([csv], { type: "text/csv;charset=utf-8" });
      const url = URL.createObjectURL(blob);
      const anchor = document.createElement("a");
      anchor.href = url;
      anchor.download = `vaulted-transactions-${new Date().toISOString().slice(0, 10)}.csv`;
      document.body.appendChild(anchor);
      anchor.click();
      anchor.remove();
      URL.revokeObjectURL(url);
      state.userMenuOpen = false;
      showToast("Transactions CSV exported.");
      return;
    }
    case "open-address-book":
      state.userMenuOpen = false;
      await loadAddressBook();
      setScreen(screens.addressBook);
      return;
    case "delete-address-book-entry":
      await invoke("delete_address_book_entry", { address: target?.dataset?.address || "", password: state.pin });
      await loadAddressBook();
      render();
      return;
    case "reset-rpc-settings":
      state.customRpc = { btcRpcUrl: "", ethRpcUrl: "", solRpcUrl: "", ltcRpcUrl: "" };
      persistAppSettingsInBackground();
      render();
      return;
    case "test-proxy-connection":
      try {
        await invoke("test_network_connection", { proxyUrl: state.socks5ProxyUrl || null, password: state.pin });
        showToast("Connection test succeeded.");
      } catch (error) {
        showToast(error?.message || String(error));
      }
      return;
    case "lock-logout":
      await invoke("clear_wallet_session").catch(() => {});
      resetAppState();
      return;
    case "lock-wallet":
      clearRefreshIntervals();
      await invoke("clear_wallet_session").catch(() => {});
      state.isLocked = true;
      state.userMenuOpen = false;
      state.modal = null;
      state.pin = "";
      clearAllFrontendSecrets();
      state.walletInfo = null;
      state.balances = {};
      state.sendLimits = {};
      state.chartCursor = null;
      setScreen(screens.pin);
      return;
      case "restore-mode-phrase":
        state.restoreFlow = "phrase";
        state.restoreMode = "phrase";
        render();
        return;
      case "restore-mode-backup":
        state.restoreFlow = "backup";
        state.restoreMode = "backup";
        render();
        return;
    case "browse-backup-file": {
      const selection = await invoke("open_file_dialog").catch(() => null);
      state.restoreBackupPath = selection ?? "";
      render();
      return;
    }
    case "open-manage-tokens":
      state.settingsTab = "tokens";
      setScreen(screens.settings);
      return;
      case "save-token-config":
        persistAppSettingsInBackground();
        state.priceCache = { data: null, timestamp: 0, promise: null };
        void loadAssetSummary().then(render).catch(() => {});
      return;
      case "send":
        state.sendForm = {
          assetKey: state.screen === screens.assetDetail ? state.assetDetail : "btc",
          recipient: "",
          amount: "",
        };
        state.sendValidation = { pending: false, error: "", requestId: state.sendValidation.requestId + 1 };
        await ensureFeeTiers(state.sendForm.assetKey);
        await loadAddressBook();
        await refreshSendLimits(state.sendForm.assetKey);
        state.modal = null;
        if (state.screen === screens.assetDetail) {
          setScreen(screens.sendForm);
        } else {
          setScreen(screens.sendSelect);
        }
        return;
    case "receive":
      state.modal = { type: "receive", assetKey: state.screen === screens.assetDetail ? state.assetDetail : "btc" };
      render();
      return;
      case "buy":
      case "more":
      return;
    case "close-modal":
      state.modal = null;
      state.cpfpDraft = null;
      render();
      return;
      case "add-custom-token": {
        const address = state.customTokenAddress.trim();
        if (!address) return;
        try {
          let token;
          if (address.startsWith("0x")) {
            token = await invoke("add_custom_token", { contractAddress: address, password: state.pin });
          } else {
            token = {
              symbol: `SPL-${address.slice(0, 4).toUpperCase()}`,
              name: "Custom SPL Token",
              coingeckoId: "",
              contractAddress: address,
              decimals: 0,
              chain: "solana",
              enabled: true,
            };
          }
          state.tokenConfig = [...getConfiguredTokens(), token];
          state.customTokenAddress = "";
          persistAppSettingsInBackground();
          showToast(`${token.symbol} added.`);
          render();
        } catch (error) {
          showToast(error?.message || String(error));
        }
        return;
      }
    case "verify-password-submit":
      await submitVerifyPasswordModal();
      return;
    case "submit-change-password": {
      if (state.modal?.type !== "changePassword") {
        return;
      }
      const currentPassword = String(state.modal.currentPassword || "");
      const newPassword = String(document.getElementById("change-password-new-input")?.value || "");
      const confirmPassword = String(document.getElementById("change-password-confirm-input")?.value || "");
      if (!newPassword) {
        state.modal = { ...state.modal, error: "Enter a new password." };
        render();
        return;
      }
      if (newPassword !== confirmPassword) {
        state.modal = { ...state.modal, error: "New passwords do not match." };
        render();
        return;
      }
      if (newPassword === currentPassword) {
        state.modal = { ...state.modal, error: "New password must be different." };
        render();
        return;
      }
      state.modal = { ...state.modal, loading: true, error: "" };
      render();
      try {
        await invoke("change_password", { currentPassword, newPassword });
        state.pin = newPassword;
        await startWalletSession(newPassword).catch(() => {});
        state.modal = null;
        showToast("Password changed successfully");
        render();
      } catch (error) {
        state.modal = {
          ...state.modal,
          loading: false,
          error: error?.message || String(error),
        };
        render();
      }
      return;
    }
    case "copy-address": {
      const address = getAssetMeta(state.modal?.assetKey).address;
      if (address) {
        await copyWithAutoClear(address, "Address");
      }
      state.modal = null;
      render();
      return;
    }
      case "copy-recovery-phrase":
        if (!ephemeralSecrets.recoveryMnemonic) {
          showToast("Recovery phrase unavailable.");
          return;
        }
        await copyWithAutoClear(ephemeralSecrets.recoveryMnemonic, "Recovery phrase");
        return;
      case "confirm-send":
        state.modal = { ...state.modal, phase: "confirm" };
        render();
        return;
      case "send-max": {
        const meta = getSelectedSendMeta();
        await ensureFeeTiers(meta.symbol);
        await refreshSendLimits(meta.symbol);
        state.sendForm.amount = formatTokenAmount(getSendableBalance(meta.symbol), {
          asset: meta.symbol,
          minDecimals: 0,
        });
        render();
        return;
      }
      case "paste-recipient": {
        const pasted = await navigator.clipboard.readText().catch(() => "");
        if (pasted) {
          state.sendForm.recipient = pasted.trim();
          void validateSendRecipient(getSelectedSendMeta().symbol, state.sendForm.recipient);
          render();
        }
        return;
      }
      case "review-send-transaction":
        if (!isSendScreenValid()) {
          return;
        }
        setScreen(screens.sendReview);
        return;
      case "slide-send":
        if (!isSendScreenValid()) {
          return;
        }
        if (state.sendSuccessTimer) {
          clearTimeout(state.sendSuccessTimer);
          state.sendSuccessTimer = null;
        }
        const sendMeta = getSelectedSendMeta();
        if (sendMeta.symbol === "BTC") {
          const amountSat = Math.floor(Number(state.sendForm.amount || 0) * 100_000_000);
          state.loading = true;
          state.loadingMessage = "Broadcasting...";
          render();
          try {
            const txId = await invoke("broadcast_btc_tx", {
              sessionToken: requireSessionToken(),
              recipient: getEffectiveSendRecipient(),
              amountSat,
              feeRateSatPerVb: getSelectedBtcFeeRate(),
              selectedUtxos: state.selectedUtxos.length ? state.selectedUtxos : null,
              fiatValueAtTime: getFiatValueAtSendTime(),
            });
            addLocalPendingTransaction({
              symbol: sendMeta.symbol,
              amount: state.sendForm.amount || "0.00",
              address: state.sendForm.recipient,
              txId,
              network: sendMeta.title,
            });
            state.modal = null;
            setScreen(screens.sendSuccess);
            state.sendSuccessTimer = setTimeout(() => {
              if (state.screen === screens.sendSuccess) {
                state.sendSuccessTimer = null;
                setScreen(screens.dashboard, { force: true });
              }
            }, 3000);
          } catch (error) {
            showToast(error?.message || String(error));
          } finally {
            state.loading = false;
            state.loadingMessage = "";
            render();
          }
          return;
        }

        if (sendMeta.symbol === "ETH") {
          const amountWei = ethToWeiString(state.sendForm.amount || "0");
          state.loading = true;
          state.loadingMessage = "Broadcasting...";
          render();
          try {
            const txId = await invoke("broadcast_eth_tx", {
              sessionToken: requireSessionToken(),
              recipient: getEffectiveSendRecipient(),
              amountWei,
              ...getSelectedFeeInvokeParams(sendMeta.symbol),
              fiatValueAtTime: getFiatValueAtSendTime(),
            });
            addLocalPendingTransaction({
              symbol: sendMeta.symbol,
              amount: state.sendForm.amount || "0.00",
              address: state.sendForm.recipient,
              txId,
              network: sendMeta.title,
            });
            state.modal = null;
            setScreen(screens.sendSuccess);
            state.sendSuccessTimer = setTimeout(() => {
              if (state.screen === screens.sendSuccess) {
                state.sendSuccessTimer = null;
                setScreen(screens.dashboard, { force: true });
              }
            }, 3000);
          } catch (error) {
            showToast(error?.message || String(error));
          } finally {
            state.loading = false;
            state.loadingMessage = "";
            render();
          }
          return;
        }

        if (sendMeta.symbol === "SOL") {
          state.loading = true;
          state.loadingMessage = "Broadcasting...";
          render();
          try {
            const txId = await invoke("broadcast_sol_tx", {
              sessionToken: requireSessionToken(),
              recipient: getEffectiveSendRecipient(),
              amountSol: state.sendForm.amount || "0",
              computeUnitPriceMicrolamports: getSelectedSolPriorityFee(),
              fiatValueAtTime: getFiatValueAtSendTime(),
            });
            addLocalPendingTransaction({
              symbol: sendMeta.symbol,
              amount: state.sendForm.amount || "0.00",
              address: state.sendForm.recipient,
              txId,
              network: sendMeta.title,
            });
            state.modal = null;
            setScreen(screens.sendSuccess);
            state.sendSuccessTimer = setTimeout(() => {
              if (state.screen === screens.sendSuccess) {
                state.sendSuccessTimer = null;
                setScreen(screens.dashboard, { force: true });
              }
            }, 3000);
          } catch (error) {
            showToast(error?.message || String(error));
          } finally {
            state.loading = false;
            state.loadingMessage = "";
            render();
          }
          return;
        }

        if (sendMeta.symbol === "LTC") {
          state.loading = true;
          state.loadingMessage = "Broadcasting...";
          render();
          try {
            const txId = await invoke("broadcast_ltc_tx", {
              sessionToken: requireSessionToken(),
              recipient: getEffectiveSendRecipient(),
              amountLtc: state.sendForm.amount || "0",
              fiatValueAtTime: getFiatValueAtSendTime(),
            });
            addLocalPendingTransaction({
              symbol: sendMeta.symbol,
              amount: state.sendForm.amount || "0.00",
              address: state.sendForm.recipient,
              txId,
              network: sendMeta.title,
            });
            state.modal = null;
            setScreen(screens.sendSuccess);
            state.sendSuccessTimer = setTimeout(() => {
              if (state.screen === screens.sendSuccess) {
                state.sendSuccessTimer = null;
                setScreen(screens.dashboard, { force: true });
              }
            }, 3000);
          } catch (error) {
            showToast(error?.message || String(error));
          } finally {
            state.loading = false;
            state.loadingMessage = "";
            render();
          }
          return;
        }

        if (sendMeta.symbol === "USDT" || sendMeta.symbol === "USDC") {
          state.loading = true;
          state.loadingMessage = "Broadcasting...";
          render();
          try {
            const txId = await invoke("broadcast_eth_erc20_tx", {
              sessionToken: requireSessionToken(),
              recipient: getEffectiveSendRecipient(),
              amount: state.sendForm.amount || "0",
              symbol: sendMeta.symbol,
              ...getSelectedFeeInvokeParams(sendMeta.symbol),
              fiatValueAtTime: getFiatValueAtSendTime(),
            });
            addLocalPendingTransaction({
              symbol: sendMeta.symbol,
              amount: state.sendForm.amount || "0.00",
              address: state.sendForm.recipient,
              txId,
              network: "Ethereum",
            });
            state.modal = null;
            setScreen(screens.sendSuccess);
            state.sendSuccessTimer = setTimeout(() => {
              if (state.screen === screens.sendSuccess) {
                state.sendSuccessTimer = null;
                setScreen(screens.dashboard, { force: true });
              }
            }, 3000);
          } catch (error) {
            showToast(error?.message || String(error));
          } finally {
            state.loading = false;
            state.loadingMessage = "";
            render();
          }
          return;
        }

        showToast(`Unsupported asset: ${sendMeta.symbol}`);
        return;
    case "begin-restore":
      state.flow = "import";
      state.pin = "";
      clearSensitiveDomInputs();
      setScreen(screens.pin);
      return;
      case "restore-from-backup":
        {
        const backupPinInput = document.getElementById("backup-pin-input");
        const restorePin = String(backupPinInput?.value || "").trim();
        if (!state.restoreBackupPath || !restorePin) {
          return;
        }
        await withLoading(async () => {
          try {
            state.walletInfo = await invoke("restore_wallet_from_encrypted_backup", {
              pin: restorePin,
              walletName: "Main Wallet",
              passphrase: state.restorePassphrase,
            });
            state.pin = restorePin;
            await startWalletSession(restorePin);
            await refreshWalletManifest();
            state.activeWalletId = "Main Wallet";
            const restoredWallet = getWalletByName("Main Wallet");
            if (restoredWallet) {
              state.walletInfo = {
                btcAddress: restoredWallet.btcAddress,
                ethAddress: restoredWallet.ethAddress,
                solAddress: restoredWallet.solAddress,
                ltcAddress: restoredWallet.ltcAddress,
                xmrAddress: restoredWallet.xmrAddress,
              };
            }
            await fetchAndUpdatePrices();
            await fetchAndUpdateBalances();
            await loadTxHistory();
            startRefreshIntervals();
            lastInteractionAt = Date.now();
            clearBackupRestoreState();
            clearPassphraseState();
            clearSensitiveDomInputs();
            setScreen(screens.dashboard, { force: true });
          } catch (e) {
            showError(`Import failed: ${String(e)}`);
            throw e;
          } finally {
            if (backupPinInput) {
              backupPinInput.value = "";
            }
          }
        });
        return;
        }
    case "submit-pin":
      await handlePinContinue();
      return;
    case "continue-from-recovery":
      void syncScreenProtection();
      clearRecoveryPhraseState();
      clearSensitiveDomInputs();
      setScreen(screens.dashboard);
      return;
      case "download-backup":
        if (!ephemeralSecrets.recoveryMnemonic || !state.pin) {
          showToast("Recovery phrase unavailable.");
          return;
        }
        requirePassword(async () => {
          let backupPath = "";
          await withLoading(async () => {
            backupPath = await invoke("export_encrypted_phrase", {
              phrase: ephemeralSecrets.recoveryMnemonic,
              pin: state.pin,
              walletName: getActiveWalletName(),
            });
          });
          showToast(`Backup saved: ${backupPath}`);
        });
        return;
      case "refresh-addresses":
        await withLoading(async () => {
          state.walletInfo = await invoke("get_addresses", { password: state.pin });
          await refreshWalletManifest();
          await loadBalances();
          await loadTxHistory();
          startRefreshIntervals();
        });
        return;
    case "go-dashboard":
      if (state.walletInfo) {
        setScreen(screens.dashboard);
      }
      return;
    case "open-settings":
      if (state.walletInfo) {
        setScreen(screens.settings);
      }
      return;
    case "open-swap":
      resetSwapFlow({ preserveAssets: true });
      setScreen(screens.swap);
      return;
    case "swap-assets": {
      const nextPayAsset = state.swapReceiveAsset;
      state.swapReceiveAsset = state.swapPayAsset;
      state.swapPayAsset = nextPayAsset;
      state.swapReceiveAmount = "0.00";
      state.swapQuote = null;
      state.swapQuoteError = "";
      updateSwapScreenUI();
      scheduleSwapQuoteRefresh();
      return;
    }
    case "review-swap":
      if (!state.swapQuote) {
        return;
      }
      state.swapStep = "review";
      render();
      return;
    case "swap-back-to-quote":
      state.swapStep = "quote";
      render();
      updateSwapScreenUI();
      return;
    case "swap-back-to-dashboard":
      resetSwapFlow({ preserveAssets: true });
      setScreen(screens.dashboard, { force: true });
      return;
    case "transactions-all":
      state.transactionFilter = "all";
      render();
      return;
    case "transactions-pending":
      state.transactionFilter = "pending";
      render();
      return;
    case "bump-btc-fee": {
      const txid = target?.dataset?.txid;
      if (!txid) return;
      await ensureFeeTiers("BTC");
      const current = getSelectedBtcFeeRate() || 1;
      const bumpedRate = Math.ceil(current * 1.25);
      try {
        const replacementTxid = await invoke("bump_btc_fee", {
          sessionToken: requireSessionToken(),
          originalTxid: txid,
          feeRateSatPerVb: bumpedRate,
        });
        showToast(`Replacement broadcast: ${formatCompactAddress(replacementTxid)}`);
        await loadTxHistory();
        render();
      } catch (error) {
        showToast(error?.message || String(error));
      }
      return;
    }
    case "cpfp-btc-fee": {
      const txid = target?.dataset?.txid;
      if (!txid) return;
      await ensureFeeTiers("BTC");
      const targetRate = Math.max(getSelectedBtcFeeRate() || 1, 5);
      state.cpfpDraft = {
        parentTxid: txid,
        childInput: `${formatCompactAddress(txid)}:change`,
        targetFeeRateSatPerVb: targetRate,
        childVbytes: 111,
      };
      state.modal = { type: "cpfpConfirm" };
      render();
      return;
    }
    case "confirm-cpfp-btc": {
      const draft = state.cpfpDraft;
      if (!draft?.parentTxid) return;
      state.modal = null;
      try {
        const childTxid = await invoke("cpfp_btc_tx", {
          sessionToken: requireSessionToken(),
          parentTxid: draft.parentTxid,
          targetFeeRateSatPerVb: draft.targetFeeRateSatPerVb,
        });
        state.cpfpDraft = null;
        showToast(`CPFP broadcast: ${formatCompactAddress(childTxid)}`);
        await loadTxHistory();
        render();
      } catch (error) {
        state.modal = { type: "cpfpConfirm" };
        showToast(error?.message || String(error));
        render();
      }
      return;
    }
    case "edit-tx-label": {
      const txid = target?.dataset?.txid;
      if (!txid) return;
      const label = window.prompt("Transaction label", "") || "";
      await invoke("set_tx_label", { txid, label, password: state.pin }).catch((error) => {
        showToast(error?.message || String(error));
      });
      await loadTxHistory();
      render();
      return;
    }
    case "refresh-swap-status":
      await pollSwapStatus();
      return;
    case "open-transaction-link":
      if (!target.dataset.txUrl) {
        return;
      }
      await invoke("open_external_transaction", { url: target.dataset.txUrl }).catch((error) => {
        showToast(error?.message || String(error));
      });
      return;
    case "open-swap-status-link":
      if (!state.swapOrder?.id) {
        return;
      }
      await invoke("open_external_swap", { url: `https://sideshift.ai/shifts/${state.swapOrder.id}` }).catch((error) => {
        showToast(error?.message || String(error));
      });
      return;
    case "confirm-swap": {
      if (!state.swapQuote) {
        return;
      }
      const toAddress = getSwapTargetAddress(state.swapReceiveAsset);
      const refundAddress = getSwapTargetAddress(state.swapPayAsset);
      if (!toAddress || !refundAddress) {
        showToast("Missing wallet address for this swap pair.");
        return;
      }
        state.loading = true;
        state.loadingMessage = "Creating swap...";
        render();
        try {
        const order = await invoke("create_swap_order", {
          fromSymbol: state.swapPayAsset,
          toSymbol: state.swapReceiveAsset,
          fromAmount: Number(state.swapAmount),
          toAddress,
          refundAddress,
        });
        state.swapOrder = order;

          let txId = "";
          state.loadingMessage = "Broadcasting deposit...";
          render();
          try {
            txId = await invoke("broadcast_swap_deposit", {
              request: {
                fromSymbol: state.swapPayAsset,
                sessionToken: requireSessionToken(),
                recipient: order.depositAddress,
                amount: String(order.depositAmount || state.swapAmount),
              },
            });
          } catch (broadcastError) {
            const message = broadcastError?.message || String(broadcastError);
            if (/not implemented|unsupported/i.test(message)) {
              showToast("Swap order created. Send the deposit manually to the shown address.");
            } else {
              throw broadcastError;
            }
          }

          state.swapBroadcastTxId = txId;
        await loadTxHistory();
        state.swapStatus = "waiting";
        state.swapStep = "status";
        render();
        await pollSwapStatus();
      } catch (error) {
        showToast(error?.message || String(error));
      } finally {
        state.loading = false;
        state.loadingMessage = "";
        render();
      }
      return;
    }
      default:
        return;
    }
  }

async function submitPinFlow() {
  if (state.pin.length < 6) {
    state.error = "PIN must be at least 6 characters.";
    render();
    return;
  }

  if (state.isLocked) {
    state.loading = true;
    state.loadingMessage = "Unlocking...";
    render();
    try {
      const walletInfo = await invoke("get_addresses", { password: state.pin });
      state.walletInfo = walletInfo;
      state.isLocked = false;
      state.walletDataLoaded = false;
      state.walletDataLoading = false;
      state.balances = {};
      state.transactions = {};
      state.pnlSummary = [];
      lastInteractionAt = Date.now();
      state.loading = false;
      state.loadingMessage = "";
      setScreen(screens.dashboard, { force: true });
      void startWalletSession().catch(() => {});
    } catch (error) {
      state.loading = false;
      state.loadingMessage = "";
      state.error = error?.message || String(error);
      render();
    }
    return;
  }

  await withLoading(async () => {
    if (ephemeralSecrets.restoreMnemonic) {
      try {
          const restored = await invoke("restore_wallet", {
          mnemonic: ephemeralSecrets.restoreMnemonic,
          password: state.pin,
          walletName: "Main Wallet",
          passphrase: state.restorePassphrase,
        });
        state.walletInfo = restored;
        await startWalletSession();
        state.activeWalletId = "Main Wallet";
        state.walletDataLoaded = false;
        state.walletDataLoading = false;
        lastInteractionAt = Date.now();
        clearRestorePhraseState();
        clearRecoveryPhraseState();
        clearSensitiveDomInputs();
        setScreen(screens.dashboard, { force: true });
        return;
      } catch (error) {
        throw error;
      }
    }

    if (state.pendingRestoreWalletName || state.flow === "import") {
      const mnemonic = getRestoreMnemonic();
      try {
        const restored = await invoke("restore_wallet", {
          mnemonic,
          password: state.pin,
          walletName: "Main Wallet",
          passphrase: state.restorePassphrase,
        });
        state.walletInfo = restored;
        await startWalletSession();
        state.activeWalletId = state.pendingRestoreWalletName || "Main Wallet";
        state.walletDataLoaded = false;
        state.walletDataLoading = false;
        lastInteractionAt = Date.now();
        clearRestorePhraseState();
        clearRecoveryPhraseState();
        clearSensitiveDomInputs();
        setScreen(screens.dashboard, { force: true });
        return;
      } catch (error) {
        throw error;
      }
    }

    let created;
    try {
      created = await invoke("create_wallet", {
        password: state.pin,
        walletName: "Main Wallet",
        passphrase: state.createPassphrase,
        addressType: state.createBtcAddressType,
      });
    } catch (error) {
      throw error;
    }
      if (created) {
        state.createPassphrase = "";
        await startWalletSession();
        state.walletInfo = {
          btcAddress: created.btcAddress,
          ethAddress: created.ethAddress,
          solAddress: created.solAddress,
          ltcAddress: created.ltcAddress,
          xmrAddress: created.xmrAddress,
        };
        state.activeWalletId = "Main Wallet";
        state.walletDataLoaded = false;
        state.walletDataLoading = false;
        lastInteractionAt = Date.now();
      try {
        requirePassword(async () => {
          try {
            ephemeralSecrets.recoveryMnemonic = await invoke("reveal_pending_mnemonic");
          } catch (_err) {
            ephemeralSecrets.recoveryMnemonic = "";
          }
          state.info = "";
          setScreen(screens.recovery, { force: true });
        });
      } catch (_err) {
        ephemeralSecrets.recoveryMnemonic = "";
      }
    }
  });

}

function renderAddressBook() {
  return renderAddressBookComponent({ escapeHtml, state });
}

async function withLoading(work) {
  state.loading = true;
  state.loadingMessage = "";
  render();

  try {
    await work();
  } catch (error) {
    state.error = error?.message || String(error);
  } finally {
    state.loading = false;
    state.loadingMessage = "";
    render();
  }
}

window.addEventListener("DOMContentLoaded", () => {
  void purgeWebviewState();

  ["mousemove", "keydown", "click"].forEach((eventName) => {
    document.addEventListener(eventName, markUserInteraction, { passive: true });
  });

  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && state.openDropdown) {
      state.openDropdown = null;
      renderDropdownOverlay();
    }
  });

  window.addEventListener("blur", () => {
    if (state.screen === screens.recovery && ephemeralSecrets.recoveryMnemonic) {
      clearRecoveryPhraseState();
      const node = document.querySelector("[data-recovery-phrase]");
      if (node) node.textContent = "";
      render();
    }
  });

  void listen("wallet-lock", () => {
    if (isAuthenticatedScreen()) {
      clearRefreshIntervals();
      state.pin = "";
      state.sessionToken = null;
      clearAllFrontendSecrets();
      void purgeWebviewState();
      state.walletInfo = null;
      state.isLocked = true;
      state.userMenuOpen = false;
      state.modal = null;
      setScreen(screens.pin, { force: true });
    }
  });
  setInterval(() => {
    void checkIdleAutoLock();
  }, IDLE_CHECK_MS);
  render();
  void (async () => {
    try {
      const hasLocalAccount = await invoke("has_local_account_files");
      if (hasLocalAccount) {
        state.isLocked = true;
        setScreen(screens.pin, { force: true });
      }
    } catch {}
    await syncScreenProtection();
  })();
});

window.addEventListener("beforeunload", () => {
  void invoke("clear_wallet_session").catch(() => {});
  clearAllFrontendSecrets();
  clearRuntimeCaches();
  try {
    window.localStorage.clear();
  } catch {}
  try {
    window.sessionStorage.clear();
  } catch {}
});



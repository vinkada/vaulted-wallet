export const screens = {
  startup: "startup",
  pin: "pin",
  recovery: "recovery",
  restore: "restore",
  dashboard: "dashboard",
  manageTokens: "manage-tokens",
  addressBook: "address-book",
  assetDetail: "asset-detail",
  sendSelect: "send-select",
  sendForm: "send-form",
  sendReview: "send-review",
  sendSuccess: "send-success",
  swap: "swap",
  settings: "settings",
};

export const ALL_TOKENS = [
  { symbol: "BTC", name: "Bitcoin", coingeckoId: "bitcoin", icon: "/cryptologos/btc.png" },
  { symbol: "SOL", name: "Solana", coingeckoId: "solana", icon: "/cryptologos/sol.png" },
  { symbol: "ETH", name: "Ethereum", coingeckoId: "ethereum", icon: "/cryptologos/eth.png" },
  { symbol: "LTC", name: "Litecoin", coingeckoId: "litecoin", icon: "/cryptologos/ltc.png" },
  { symbol: "USDT", name: "Tether", coingeckoId: "tether", icon: "/cryptologos/usdt.png" },
  { symbol: "USDC", name: "USD Coin", coingeckoId: "usd-coin", icon: "/cryptologos/usdc.png" },
  { symbol: "USDC-SOL", name: "USD Coin (Solana)", coingeckoId: "usd-coin", icon: "/cryptologos/usdc.png", chain: "solana", contractAddress: "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v", decimals: 6 },
  { symbol: "USDT-SOL", name: "Tether (Solana)", coingeckoId: "tether", icon: "/cryptologos/usdt.png", chain: "solana", contractAddress: "Es9vMFrzaCERmJfrF4H2FYD4cD9VQoGUMY6fDKe9S8w", decimals: 6 },
];

export const DEFAULT_TOKEN_ORDER = ["BTC", "SOL", "ETH", "LTC", "USDT", "USDC", "USDC-SOL", "USDT-SOL"];
export const TRANSFER_SUPPORTED_SYMBOLS = ["BTC", "ETH", "SOL", "LTC", "USDT", "USDC", "USDC-SOL", "USDT-SOL"];
export const PRICE_CACHE_TTL = 2_000;
export const CLIPBOARD_AUTO_CLEAR_MS = 60_000;
export const IDLE_CHECK_MS = 15_000;
export const IDLE_TIMEOUT_OPTIONS = [
  { value: 1, label: "1 min" },
  { value: 5, label: "5 min" },
  { value: 15, label: "15 min" },
  { value: 30, label: "30 min" },
  { value: 0, label: "Never" },
];

export function createInitialMarketData() {
  return ALL_TOKENS.reduce((accumulator, token) => {
    accumulator[token.symbol.toLowerCase()] = { price: null, change24h: null, chart: {}, loading: false, error: "" };
    return accumulator;
  }, {});
}

export function getDefaultTokenConfig() {
  return DEFAULT_TOKEN_ORDER.map((symbol) => {
    const token = ALL_TOKENS.find((entry) => entry.symbol === symbol);
    return {
      symbol,
      enabled: true,
      coingeckoId: token?.coingeckoId || symbol.toLowerCase(),
    };
  });
}

export const state = {
  screen: screens.startup,
  currentScreen: screens.startup,
  loading: false,
  loadingMessage: "",
  error: "",
  info: "",
  flow: null,
  pin: "",
  restoreFlow: "phrase",
  restoreMode: "phrase",
  restoreWordCount: 12,
  restoreBackupPath: "",
  createPassphrase: "",
  createBtcAddressType: "segwit",
  restorePassphrase: "",
  walletInfo: null,
  balances: {},
  sendLimits: {},
  assetDetail: "btc",
  swapAmount: "",
  swapPayAsset: "BTC",
  swapReceiveAsset: "ETH",
  assetRange: "1D",
  transactionFilter: "all",
  marketData: createInitialMarketData(),
  modal: null,
  sendForm: {
    assetKey: "btc",
    recipient: "",
    amount: "",
  },
  coinControlEnabled: false,
  utxos: [],
  selectedUtxos: [],
  cpfpDraft: null,
  sendValidation: {
    pending: false,
    error: "",
    requestId: 0,
  },
  resolvedRecipient: null,
  feeTiers: {},
  feePreferences: {
    BTC: { tier: "medium", customSatPerVb: "" },
    ETH: { tier: "medium", customTipGwei: "", customCapGwei: "" },
    SOL: { tier: "medium", customMicrolamports: "" },
  },
  sendSuccessTimer: null,
  transactions: {},
  addressBook: [],
  chartCursor: null,
  chartCache: {},
  chartRequests: {},
  chartFetchTimer: null,
  priceCache: {
    data: null,
    timestamp: 0,
    promise: null,
  },
  walletDataLoaded: false,
  walletDataLoading: false,
  tokenConfigLoaded: false,
  tokenConfig: [],
  sessionToken: null,
  settingsTab: "general",
  settingsPersisting: false,
  toast: "",
  toastTimer: null,
  userMenuOpen: false,
  screenshotProtection: true,
  hideBalances: false,
  idleTimeoutMinutes: 5,
  customRpc: { btcRpcUrl: "", ethRpcUrl: "", solRpcUrl: "", ltcRpcUrl: "" },
  socks5ProxyUrl: "",
  revealSensitive: false,
  openDropdown: null,
  addWalletMode: false,
  addWalletName: "",
  customTokenAddress: "",
  wallets: [],
  activeWalletId: "Main Wallet",
  previousScreen: screens.startup,
  pendingRestoreWalletName: null,
  isLocked: false,
  signedResults: {
    btc: "",
    eth: "",
  },
  swapStep: "quote",
  swapQuote: null,
  swapQuoteError: "",
  swapQuoteLoading: false,
  swapQuoteTimer: null,
  swapOrder: null,
  swapStatus: "",
  swapStatusTimer: null,
  swapBroadcastTxId: "",
  swapReceiveAmount: "0.00",
  portfolioTotal: 0,
  refreshIntervals: [],
  intervalsStarted: false,
  prices: {},
  pnlSummary: [],
  shamirThreshold: 2,
  shamirTotalShares: 3,
  shamirShares: [],
};

export const ephemeralSecrets = {
  recoveryMnemonic: "",
  restoreMnemonic: "",
};

export function updateState(patch) {
  Object.assign(state, patch);
  return state;
}

use std::{
    ffi::c_void,
    fs,
    path::{Path, PathBuf},
};

use aes_gcm::{
    Aes256Gcm, KeyInit, Nonce,
    aead::{Aead, generic_array::GenericArray},
};
use argon2::{Algorithm, Argon2, Params, Version};
use rand::{TryRngCore, rngs::OsRng};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use zeroize::Zeroizing;

#[cfg(target_os = "windows")]
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    },
};

const SALT_LEN: usize = 32;
const NONCE_LEN: usize = 12;
const KEY_LEN: usize = 32;
const DPAPI_LEN_LEN: usize = 4;
const CONFIG_FILE_NAME: &str = "vaulted.config.enc";
const SECRETS_FILE_NAME: &str = "vaulted.secrets.enc";
const LEGACY_VAULT_FILE_NAME: &str = "vault.enc";
const LEGACY_MANIFEST_FILE_NAME: &str = "manifest.json";
const LEGACY_SETTINGS_FILE_NAME: &str = "settings.enc";
const LEGACY_TX_HISTORY_FILE_NAME: &str = "tx_history.enc";
const DATA_DIR_ENV: &str = "VAULTED_DATA_DIR";
const ARGON2_M_COST_KIB: u32 = 32 * 1024;
const ARGON2_T_COST: u32 = 2;
const ARGON2_P_COST: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WalletEntry {
    pub name: String,
    pub vault_file: String,
    pub btc_address: String,
    pub eth_address: String,
    #[serde(default)]
    pub sol_address: String,
    #[serde(default)]
    pub ltc_address: String,
    #[serde(default)]
    pub passphrase_protected: bool,
    #[serde(default = "default_btc_address_type")]
    pub address_type: String,
    #[serde(default)]
    pub btc_change_index: u32,
    #[serde(default)]
    pub ltc_change_index: u32,
    #[serde(default)]
    pub watch_only: bool,
    #[serde(default)]
    pub xpub: Option<String>,
}

fn default_btc_address_type() -> String {
    "legacy".to_owned()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TokenConfig {
    pub symbol: String,
    pub enabled: bool,
    pub coingecko_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub contract_address: String,
    #[serde(default)]
    pub decimals: u8,
    #[serde(default)]
    pub chain: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WalletManifest {
    pub wallets: Vec<WalletEntry>,
    pub active: String,
    #[serde(default = "default_enabled_tokens")]
    pub enabled_tokens: Vec<TokenConfig>,
    #[serde(default)]
    pub utxo_labels: Vec<UtxoLabel>,
}

impl Default for WalletManifest {
    fn default() -> Self {
        Self {
            wallets: Vec::new(),
            active: String::new(),
            enabled_tokens: default_enabled_tokens(),
            utxo_labels: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct UtxoLabel {
    pub txid: String,
    pub vout: u32,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AppSettings {
    #[serde(default = "default_enabled_tokens")]
    pub enabled_tokens: Vec<TokenConfig>,
    #[serde(default = "default_true")]
    pub screenshot_protection: bool,
    #[serde(default)]
    pub hide_balances: bool,
    #[serde(default = "default_idle_timeout")]
    pub idle_timeout_minutes: u32,
    #[serde(default)]
    pub custom_rpc: CustomRpcSettings,
    #[serde(default)]
    pub socks5_proxy_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct CustomRpcSettings {
    #[serde(default)]
    pub btc_rpc_url: String,
    #[serde(default)]
    pub eth_rpc_url: String,
    #[serde(default)]
    pub sol_rpc_url: String,
    #[serde(default)]
    pub ltc_rpc_url: String,
}

fn default_idle_timeout() -> u32 {
    5
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            enabled_tokens: default_enabled_tokens(),
            screenshot_protection: true,
            hide_balances: false,
            idle_timeout_minutes: 5,
            custom_rpc: CustomRpcSettings::default(),
            socks5_proxy_url: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Transaction {
    pub tx_type: String,
    pub symbol: String,
    pub amount: String,
    pub address: String,
    pub timestamp: u64,
    pub tx_id: String,
    pub fee: String,
    pub status: String,
    pub network: String,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub fiat_value_at_time: Option<String>,
    #[serde(default)]
    pub cost_basis_fiat: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct TransactionHistory {
    #[serde(default)]
    pub transactions: Vec<Transaction>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct AddressBookEntry {
    pub label: String,
    pub address: String,
    pub symbol: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct AddressBook {
    #[serde(default)]
    pub entries: Vec<AddressBookEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
struct ConfigBundle {
    #[serde(default)]
    manifest: WalletManifest,
    #[serde(default)]
    settings: AppSettings,
    #[serde(default)]
    tx_history: TransactionHistory,
    #[serde(default)]
    address_book: AddressBook,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
struct SecretsBundle {
    #[serde(default)]
    wallets: Vec<StoredWalletSecret>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct StoredWalletSecret {
    name: String,
    seed: Vec<u8>,
}

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("APPDATA is not set")]
    MissingAppData,
    #[error("vault file is truncated or malformed")]
    InvalidFormat,
    #[error("failed to derive encryption key")]
    KeyDerivation,
    #[error("failed to encrypt seed")]
    Encrypt,
    #[error("failed to decrypt seed")]
    Decrypt,
    #[error("invalid wallet name")]
    InvalidWalletName,
    #[error("wallet already exists")]
    WalletAlreadyExists,
    #[error("wallet not found")]
    WalletNotFound,
    #[error("failed to serialize manifest")]
    ManifestSerialize,
    #[error("failed to deserialize manifest")]
    ManifestDeserialize,
    #[error("dpapi error code: {0}")]
    Dpapi(u32),
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
}

type EncryptedEnvelope = ([u8; SALT_LEN], [u8; NONCE_LEN], Vec<u8>);

pub fn store_master_seed(
    seed: Zeroizing<Vec<u8>>,
    password: Zeroizing<String>,
) -> Result<PathBuf, StorageError> {
    store_master_seed_named(seed, password, "Main Wallet")
}

pub fn load_master_seed(password: Zeroizing<String>) -> Result<Zeroizing<Vec<u8>>, StorageError> {
    load_master_seed_named(password, "Main Wallet")
}

pub fn store_master_seed_named(
    seed: Zeroizing<Vec<u8>>,
    password: Zeroizing<String>,
    wallet_name: &str,
) -> Result<PathBuf, StorageError> {
    let normalized_name = normalize_wallet_name(wallet_name)?;
    let path = secrets_path()?;
    let mut secrets = if path.exists() {
        load_secrets_bundle(clone_zeroizing_string(&password))?
    } else {
        load_legacy_secrets_bundle(clone_zeroizing_string(&password))?.unwrap_or_default()
    };

    upsert_secret_entry(&mut secrets, &normalized_name, seed);
    save_secrets_bundle(&secrets, password)?;
    Ok(path)
}

pub fn load_master_seed_named(
    password: Zeroizing<String>,
    wallet_name: &str,
) -> Result<Zeroizing<Vec<u8>>, StorageError> {
    let normalized_name = normalize_wallet_name(wallet_name)?;
    if secrets_path()?.exists() {
        let secrets = load_secrets_bundle(password)?;
        return secrets
            .wallets
            .into_iter()
            .find(|entry| entry.name == normalized_name)
            .map(|entry| Zeroizing::new(entry.seed))
            .ok_or(StorageError::WalletNotFound);
    }

    let legacy = load_legacy_secrets_bundle(password)?;
    legacy
        .unwrap_or_default()
        .wallets
        .into_iter()
        .find(|entry| entry.name == normalized_name)
        .map(|entry| Zeroizing::new(entry.seed))
        .ok_or(StorageError::WalletNotFound)
}

pub fn wallet_name_exists(
    wallet_name: &str,
    password: &Zeroizing<String>,
) -> Result<bool, StorageError> {
    let normalized_name = normalize_wallet_name(wallet_name)?;
    let manifest = load_wallet_manifest_for_update(password)?;
    Ok(manifest.wallets.iter().any(|entry| {
        normalize_wallet_name(&entry.name).ok().as_deref() == Some(normalized_name.as_str())
    }))
}

pub fn save_wallet_manifest_with_password(
    manifest: &WalletManifest,
    password: Zeroizing<String>,
) -> Result<(), StorageError> {
    let mut bundle = load_config_bundle_for_update(&password)?;
    bundle.manifest = manifest.clone();
    if bundle.settings.enabled_tokens.is_empty() {
        bundle.settings.enabled_tokens = manifest.enabled_tokens.clone();
    }
    save_config_bundle(&bundle, password)
}

fn load_config_bundle_for_update(
    password: &Zeroizing<String>,
) -> Result<ConfigBundle, StorageError> {
    match load_config_bundle(clone_zeroizing_string(password)) {
        Ok(bundle) => Ok(bundle),
        Err(StorageError::Decrypt) | Err(StorageError::InvalidFormat)
            if can_rebuild_config_with_password(password) =>
        {
            Ok(ConfigBundle::default())
        }
        Err(error) => Err(error),
    }
}

fn can_rebuild_config_with_password(password: &Zeroizing<String>) -> bool {
    match secrets_path() {
        Ok(path) if path.exists() => load_secrets_bundle(clone_zeroizing_string(password)).is_ok(),
        Ok(_) => load_legacy_secrets_bundle(clone_zeroizing_string(password))
            .map(|legacy| legacy.is_some())
            .unwrap_or(false),
        Err(_) => false,
    }
}

fn load_wallet_manifest_for_update(
    password: &Zeroizing<String>,
) -> Result<WalletManifest, StorageError> {
    load_config_bundle_for_update(password).map(|bundle| bundle.manifest)
}

pub fn load_wallet_manifest(password: Zeroizing<String>) -> Result<WalletManifest, StorageError> {
    Ok(load_config_bundle(password)?.manifest)
}

pub fn verify_password(password: Zeroizing<String>) -> Result<bool, StorageError> {
    match load_config_bundle(password) {
        Ok(_) => Ok(true),
        Err(StorageError::Decrypt) => Ok(false),
        Err(StorageError::InvalidFormat) => Ok(false),
        Err(other) => Err(other),
    }
}

pub fn change_password(
    current_password: Zeroizing<String>,
    new_password: Zeroizing<String>,
) -> Result<(), StorageError> {
    let config = load_config_bundle(clone_zeroizing_string(&current_password))?;
    let secrets = if secrets_path()?.exists() {
        Some(load_secrets_bundle(clone_zeroizing_string(
            &current_password,
        ))?)
    } else {
        load_legacy_secrets_bundle(clone_zeroizing_string(&current_password))?
    };

    save_config_bundle(&config, clone_zeroizing_string(&new_password))?;
    if let Some(secrets) = secrets {
        save_secrets_bundle(&secrets, new_password)?;
    }
    Ok(())
}

pub fn upsert_wallet_manifest_entry(
    wallet_name: &str,
    btc_address: &str,
    eth_address: &str,
    sol_address: &str,
    ltc_address: &str,
    password: Zeroizing<String>,
) -> Result<WalletManifest, StorageError> {
    upsert_wallet_manifest_entry_with_passphrase(
        wallet_name,
        btc_address,
        eth_address,
        sol_address,
        ltc_address,
        false,
        password,
    )
}

pub fn upsert_wallet_manifest_entry_with_passphrase(
    wallet_name: &str,
    btc_address: &str,
    eth_address: &str,
    sol_address: &str,
    ltc_address: &str,
    passphrase_protected: bool,
    password: Zeroizing<String>,
) -> Result<WalletManifest, StorageError> {
    upsert_wallet_manifest_entry_full(
        wallet_name,
        btc_address,
        eth_address,
        sol_address,
        ltc_address,
        passphrase_protected,
        "legacy",
        password,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn upsert_wallet_manifest_entry_full(
    wallet_name: &str,
    btc_address: &str,
    eth_address: &str,
    sol_address: &str,
    ltc_address: &str,
    passphrase_protected: bool,
    address_type: &str,
    password: Zeroizing<String>,
) -> Result<WalletManifest, StorageError> {
    let normalized_name = normalize_wallet_name(wallet_name)?;
    let mut manifest = load_wallet_manifest_for_update(&password)?;

    if manifest.wallets.iter().any(|entry| {
        normalize_wallet_name(&entry.name).ok().as_deref() == Some(normalized_name.as_str())
    }) {
        return Err(StorageError::WalletAlreadyExists);
    }

    manifest.wallets.push(WalletEntry {
        name: wallet_name.trim().to_owned(),
        vault_file: SECRETS_FILE_NAME.to_owned(),
        btc_address: btc_address.to_owned(),
        eth_address: eth_address.to_owned(),
        sol_address: sol_address.to_owned(),
        ltc_address: ltc_address.to_owned(),
        passphrase_protected,
        address_type: address_type.to_owned(),
        btc_change_index: 0,
        ltc_change_index: 0,
        watch_only: false,
        xpub: None,
    });

    manifest.active = wallet_name.trim().to_owned();
    save_wallet_manifest_with_password(&manifest, password)?;
    Ok(manifest)
}

pub fn upsert_watch_only_wallet_entry(
    wallet_name: &str,
    xpub: &str,
    btc_address: &str,
    address_type: &str,
    password: Zeroizing<String>,
) -> Result<WalletManifest, StorageError> {
    let normalized_name = normalize_wallet_name(wallet_name)?;
    let mut manifest = load_wallet_manifest_for_update(&password)?;

    if let Some(entry) = manifest.wallets.iter_mut().find(|entry| {
        normalize_wallet_name(&entry.name).ok().as_deref() == Some(normalized_name.as_str())
    }) {
        if !entry.watch_only {
            return Err(StorageError::InvalidWalletName);
        }
        entry.name = wallet_name.trim().to_owned();
        entry.vault_file.clear();
        entry.btc_address = btc_address.to_owned();
        entry.eth_address.clear();
        entry.sol_address.clear();
        entry.ltc_address.clear();
        entry.passphrase_protected = false;
        entry.address_type = address_type.to_owned();
        entry.watch_only = true;
        entry.xpub = Some(xpub.to_owned());
    } else {
        manifest.wallets.push(WalletEntry {
            name: wallet_name.trim().to_owned(),
            vault_file: String::new(),
            btc_address: btc_address.to_owned(),
            eth_address: String::new(),
            sol_address: String::new(),
            ltc_address: String::new(),
            passphrase_protected: false,
            address_type: address_type.to_owned(),
            btc_change_index: 0,
            ltc_change_index: 0,
            watch_only: true,
            xpub: Some(xpub.to_owned()),
        });
    }

    manifest.active = wallet_name.trim().to_owned();
    save_wallet_manifest_with_password(&manifest, password)?;
    Ok(manifest)
}

pub fn set_utxo_label(
    txid: &str,
    vout: u32,
    label: &str,
    password: Zeroizing<String>,
) -> Result<(), StorageError> {
    let mut manifest = load_wallet_manifest(clone_zeroizing_string(&password))?;
    manifest
        .utxo_labels
        .retain(|entry| !(entry.txid == txid && entry.vout == vout));
    if !label.trim().is_empty() {
        manifest.utxo_labels.push(UtxoLabel {
            txid: txid.to_owned(),
            vout,
            label: label.trim().to_owned(),
        });
    }
    save_wallet_manifest_with_password(&manifest, password)
}

pub fn active_wallet_entry(password: Zeroizing<String>) -> Result<WalletEntry, StorageError> {
    let manifest = load_wallet_manifest(password)?;
    let active = if manifest.active.is_empty() {
        manifest.wallets.first().map(|entry| entry.name.clone())
    } else {
        Some(manifest.active)
    }
    .ok_or(StorageError::WalletNotFound)?;
    manifest
        .wallets
        .into_iter()
        .find(|entry| entry.name == active)
        .ok_or(StorageError::WalletNotFound)
}

pub fn increment_change_index(
    wallet_name: &str,
    coin: &str,
    password: Zeroizing<String>,
) -> Result<u32, StorageError> {
    let mut manifest = load_wallet_manifest(clone_zeroizing_string(&password))?;
    let entry = manifest
        .wallets
        .iter_mut()
        .find(|entry| entry.name == wallet_name)
        .ok_or(StorageError::WalletNotFound)?;
    let current = match coin {
        "BTC" => {
            let value = entry.btc_change_index;
            entry.btc_change_index = entry.btc_change_index.saturating_add(1);
            value
        }
        "LTC" => {
            let value = entry.ltc_change_index;
            entry.ltc_change_index = entry.ltc_change_index.saturating_add(1);
            value
        }
        _ => return Err(StorageError::InvalidFormat),
    };
    save_wallet_manifest_with_password(&manifest, password)?;
    Ok(current)
}

pub fn set_active_wallet(
    wallet_name: &str,
    password: Zeroizing<String>,
) -> Result<WalletManifest, StorageError> {
    let normalized_name = normalize_wallet_name(wallet_name)?;
    let mut manifest = load_wallet_manifest(clone_zeroizing_string(&password))?;
    if !manifest.wallets.iter().any(|entry| {
        normalize_wallet_name(&entry.name).ok().as_deref() == Some(normalized_name.as_str())
    }) {
        return Err(StorageError::WalletNotFound);
    }

    let selected = manifest
        .wallets
        .iter()
        .find(|entry| {
            normalize_wallet_name(&entry.name).ok().as_deref() == Some(normalized_name.as_str())
        })
        .map(|entry| entry.name.clone())
        .ok_or(StorageError::WalletNotFound)?;
    manifest.active = selected;
    save_wallet_manifest_with_password(&manifest, password)?;
    Ok(manifest)
}

pub fn load_token_config(password: Zeroizing<String>) -> Result<Vec<TokenConfig>, StorageError> {
    Ok(load_app_settings(password)?.enabled_tokens)
}

pub fn save_token_config(
    tokens: Vec<TokenConfig>,
    password: Zeroizing<String>,
) -> Result<(), StorageError> {
    let mut settings = load_app_settings(clone_zeroizing_string(&password))?;
    settings.enabled_tokens = tokens;
    save_app_settings(&settings, password)
}

pub fn save_app_settings(
    settings: &AppSettings,
    password: Zeroizing<String>,
) -> Result<(), StorageError> {
    let mut bundle = load_config_bundle(clone_zeroizing_string(&password))?;
    bundle.settings = settings.clone();
    bundle.manifest.enabled_tokens = settings.enabled_tokens.clone();
    save_config_bundle(&bundle, password)
}

pub fn load_app_settings(password: Zeroizing<String>) -> Result<AppSettings, StorageError> {
    let bundle = load_config_bundle(password)?;
    if bundle.settings.enabled_tokens.is_empty() && !bundle.manifest.enabled_tokens.is_empty() {
        Ok(AppSettings {
            enabled_tokens: bundle.manifest.enabled_tokens,
            ..bundle.settings
        })
    } else {
        Ok(bundle.settings)
    }
}

pub fn save_tx_history(
    history: &TransactionHistory,
    password: Zeroizing<String>,
) -> Result<(), StorageError> {
    let mut bundle = load_config_bundle(clone_zeroizing_string(&password))?;
    bundle.tx_history = history.clone();
    save_config_bundle(&bundle, password)
}

pub fn load_tx_history(password: Zeroizing<String>) -> Result<TransactionHistory, StorageError> {
    Ok(load_config_bundle(password)?.tx_history)
}

pub fn transactions_to_csv(transactions: &[Transaction]) -> String {
    fn escape_field(value: &str) -> String {
        if value.contains(',')
            || value.contains('"')
            || value.contains('\n')
            || value.contains('\r')
        {
            format!("\"{}\"", value.replace('"', "\"\""))
        } else {
            value.to_owned()
        }
    }

    fn iso_date(timestamp: u64) -> String {
        let seconds = if timestamp > 10_000_000_000 {
            timestamp / 1000
        } else {
            timestamp
        };
        chrono::DateTime::from_timestamp(seconds as i64, 0)
            .map(|date| date.to_rfc3339())
            .unwrap_or_else(|| seconds.to_string())
    }

    let mut csv = String::from("date,txid,asset,direction,amount,fee,fiat_value_at_time,label\n");
    for tx in transactions {
        let direction = tx.tx_type.as_str();
        let fields = [
            iso_date(tx.timestamp),
            tx.tx_id.clone(),
            tx.symbol.clone(),
            direction.to_owned(),
            tx.amount.clone(),
            tx.fee.clone(),
            tx.fiat_value_at_time.clone().unwrap_or_default(),
            tx.label.clone().unwrap_or_else(|| tx.address.clone()),
        ];
        csv.push_str(
            &fields
                .iter()
                .map(|field| escape_field(field))
                .collect::<Vec<_>>()
                .join(","),
        );
        csv.push('\n');
    }
    csv
}

pub fn set_tx_label(
    txid: &str,
    label: Option<String>,
    password: Zeroizing<String>,
) -> Result<(), StorageError> {
    let mut bundle = load_config_bundle(clone_zeroizing_string(&password))?;
    for tx in &mut bundle.tx_history.transactions {
        if tx.tx_id == txid {
            tx.label = label.clone().filter(|value| !value.trim().is_empty());
        }
    }
    save_config_bundle(&bundle, password)
}

pub fn load_address_book(password: Zeroizing<String>) -> Result<AddressBook, StorageError> {
    Ok(load_config_bundle(password)?.address_book)
}

pub fn save_address_book(
    address_book: &AddressBook,
    password: Zeroizing<String>,
) -> Result<(), StorageError> {
    let mut bundle = load_config_bundle(clone_zeroizing_string(&password))?;
    bundle.address_book = address_book.clone();
    save_config_bundle(&bundle, password)
}

pub fn active_wallet_name(password: Zeroizing<String>) -> Result<String, StorageError> {
    let manifest = load_wallet_manifest(password)?;
    if !manifest.active.is_empty() {
        return Ok(manifest.active);
    }

    manifest
        .wallets
        .first()
        .map(|entry| entry.name.clone())
        .ok_or(StorageError::WalletNotFound)
}

pub fn has_local_account_files() -> Result<bool, StorageError> {
    let config_exists = config_path()?.exists();
    let secrets_exists = secrets_path()?.exists();
    if config_exists && secrets_exists {
        return Ok(true);
    }
    if legacy_manifest_path()?.exists() {
        return Ok(true);
    }
    Ok(false)
}

pub fn encrypt_seed_to_path(
    path: &Path,
    seed: Zeroizing<Vec<u8>>,
    password: Zeroizing<String>,
) -> Result<(), StorageError> {
    encrypt_bytes_to_path(path, seed, password)
}

pub fn decrypt_seed_from_path(
    path: &Path,
    password: Zeroizing<String>,
) -> Result<Zeroizing<Vec<u8>>, StorageError> {
    decrypt_bytes_from_path(path, password)
}

fn load_config_bundle(password: Zeroizing<String>) -> Result<ConfigBundle, StorageError> {
    let path = config_path()?;
    match fs::read(path) {
        Ok(bytes) => match decrypt_config_bytes(&bytes, clone_zeroizing_string(&password)) {
            Ok(decrypted) => serde_json::from_slice(&decrypted)
                .map_err(|_| StorageError::ManifestDeserialize)
                .or_else(|_| Ok(ConfigBundle::default())),
            Err(StorageError::Decrypt) | Err(StorageError::InvalidFormat) => {
                if let Some(legacy) = try_read_legacy_config_from_same_path(&bytes)? {
                    save_config_bundle(&legacy, password)?;
                    Ok(legacy)
                } else {
                    Err(StorageError::Decrypt)
                }
            }
            Err(error) => Err(error),
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let legacy = load_legacy_config_bundle()?;
            if legacy != ConfigBundle::default() {
                save_config_bundle(&legacy, password)?;
                Ok(legacy)
            } else {
                Ok(ConfigBundle::default())
            }
        }
        Err(error) => Err(StorageError::Io(error)),
    }
}

fn save_config_bundle(
    bundle: &ConfigBundle,
    password: Zeroizing<String>,
) -> Result<(), StorageError> {
    let path = config_path()?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    let serialized =
        serde_json::to_vec_pretty(bundle).map_err(|_| StorageError::ManifestSerialize)?;
    encrypt_bytes_to_path(&path, Zeroizing::new(serialized), password)?;
    cleanup_legacy_storage_files()?;
    Ok(())
}

fn load_secrets_bundle(password: Zeroizing<String>) -> Result<SecretsBundle, StorageError> {
    let decrypted = decrypt_bytes_from_path(&secrets_path()?, password)?;
    serde_json::from_slice(&decrypted).map_err(|_| StorageError::ManifestDeserialize)
}

fn save_secrets_bundle(
    bundle: &SecretsBundle,
    password: Zeroizing<String>,
) -> Result<(), StorageError> {
    let serialized = serde_json::to_vec(bundle).map_err(|_| StorageError::ManifestSerialize)?;
    encrypt_bytes_to_path(&secrets_path()?, Zeroizing::new(serialized), password)?;
    cleanup_legacy_storage_files()?;
    Ok(())
}

fn load_legacy_config_bundle() -> Result<ConfigBundle, StorageError> {
    let manifest =
        read_dpapi_json_file::<WalletManifest>(&legacy_manifest_path()?)?.unwrap_or_default();
    let settings =
        read_dpapi_json_file::<AppSettings>(&legacy_settings_path()?)?.unwrap_or_else(|| {
            if manifest.enabled_tokens.is_empty() {
                AppSettings::default()
            } else {
                AppSettings {
                    enabled_tokens: manifest.enabled_tokens.clone(),
                    ..AppSettings::default()
                }
            }
        });
    let tx_history =
        read_dpapi_json_file::<TransactionHistory>(&legacy_tx_history_path()?)?.unwrap_or_default();
    Ok(ConfigBundle {
        manifest,
        settings,
        tx_history,
        address_book: AddressBook::default(),
    })
}

fn decrypt_config_bytes(
    bytes: &[u8],
    password: Zeroizing<String>,
) -> Result<Zeroizing<Vec<u8>>, StorageError> {
    decrypt_bytes(bytes, password)
}

fn try_read_legacy_config_from_same_path(
    bytes: &[u8],
) -> Result<Option<ConfigBundle>, StorageError> {
    match dpapi_unprotect(bytes) {
        Ok(decrypted) => serde_json::from_slice(&decrypted)
            .map(Some)
            .map_err(|_| StorageError::ManifestDeserialize),
        Err(_) => Ok(None),
    }
}

fn load_legacy_secrets_bundle(
    password: Zeroizing<String>,
) -> Result<Option<SecretsBundle>, StorageError> {
    let legacy_manifest = read_dpapi_json_file::<WalletManifest>(&legacy_manifest_path()?)?;
    let Some(manifest) = legacy_manifest else {
        return Ok(None);
    };

    let mut secrets = SecretsBundle::default();
    let wallet_names = if manifest.wallets.is_empty() {
        vec!["Main Wallet".to_owned()]
    } else {
        manifest
            .wallets
            .into_iter()
            .map(|entry| entry.name)
            .collect()
    };

    for wallet_name in wallet_names.iter() {
        let path = legacy_named_vault_path(wallet_name)?;
        if !path.exists() {
            continue;
        }
        let seed = decrypt_bytes_from_path(&path, clone_zeroizing_string(&password))?;
        upsert_secret_entry(
            &mut secrets,
            &normalize_wallet_name(wallet_name)?,
            Zeroizing::new(seed.to_vec()),
        );
    }

    if secrets.wallets.is_empty() {
        Ok(None)
    } else {
        save_secrets_bundle(&secrets, password)?;
        Ok(Some(secrets))
    }
}

fn upsert_secret_entry(bundle: &mut SecretsBundle, wallet_name: &str, seed: Zeroizing<Vec<u8>>) {
    if let Some(entry) = bundle
        .wallets
        .iter_mut()
        .find(|entry| entry.name == wallet_name)
    {
        entry.seed = seed.to_vec();
    } else {
        bundle.wallets.push(StoredWalletSecret {
            name: wallet_name.to_owned(),
            seed: seed.to_vec(),
        });
    }
}

fn encrypt_bytes_to_path(
    path: &Path,
    plaintext: Zeroizing<Vec<u8>>,
    password: Zeroizing<String>,
) -> Result<(), StorageError> {
    let (salt, nonce, dpapi_blob) = encrypt_envelope(plaintext, password)?;

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    let mut output = Vec::with_capacity(SALT_LEN + NONCE_LEN + DPAPI_LEN_LEN + dpapi_blob.len());
    output.extend_from_slice(&salt);
    output.extend_from_slice(&nonce);
    output.extend_from_slice(&(dpapi_blob.len() as u32).to_le_bytes());
    output.extend_from_slice(&dpapi_blob);
    fs::write(path, output)?;
    Ok(())
}

fn decrypt_bytes_from_path(
    path: &Path,
    password: Zeroizing<String>,
) -> Result<Zeroizing<Vec<u8>>, StorageError> {
    let file = fs::read(path)?;
    decrypt_bytes(&file, password)
}

fn decrypt_bytes(
    file: &[u8],
    password: Zeroizing<String>,
) -> Result<Zeroizing<Vec<u8>>, StorageError> {
    if file.len() < SALT_LEN + NONCE_LEN + DPAPI_LEN_LEN {
        return Err(StorageError::InvalidFormat);
    }

    let mut salt = [0u8; SALT_LEN];
    salt.copy_from_slice(&file[..SALT_LEN]);

    let mut nonce = [0u8; NONCE_LEN];
    nonce.copy_from_slice(&file[SALT_LEN..SALT_LEN + NONCE_LEN]);

    let dpapi_len_offset = SALT_LEN + NONCE_LEN;
    let dpapi_len = u32::from_le_bytes(
        file[dpapi_len_offset..dpapi_len_offset + DPAPI_LEN_LEN]
            .try_into()
            .map_err(|_| StorageError::InvalidFormat)?,
    ) as usize;

    let blob_start = dpapi_len_offset + DPAPI_LEN_LEN;
    let blob_end = blob_start
        .checked_add(dpapi_len)
        .ok_or(StorageError::InvalidFormat)?;
    if blob_end != file.len() {
        return Err(StorageError::InvalidFormat);
    }

    let wrapped = &file[blob_start..blob_end];
    let envelope = dpapi_unprotect(wrapped)?;
    let key = derive_key(password, &salt)?;
    decrypt_seed_bytes(&key, &nonce, &envelope)
}

fn encrypt_envelope(
    plaintext: Zeroizing<Vec<u8>>,
    password: Zeroizing<String>,
) -> Result<EncryptedEnvelope, StorageError> {
    let mut salt = [0u8; SALT_LEN];
    OsRng
        .try_fill_bytes(&mut salt)
        .expect("OS RNG should not fail");

    let key = derive_key(password, &salt)?;

    let mut nonce = [0u8; NONCE_LEN];
    OsRng
        .try_fill_bytes(&mut nonce)
        .expect("OS RNG should not fail");

    let ciphertext = encrypt_seed_bytes(&key, &nonce, &plaintext)?;
    let dpapi_blob = dpapi_protect(&ciphertext)?;

    Ok((salt, nonce, dpapi_blob))
}

fn derive_key(
    password: Zeroizing<String>,
    salt: &[u8; SALT_LEN],
) -> Result<Zeroizing<[u8; KEY_LEN]>, StorageError> {
    let params = Params::new(
        ARGON2_M_COST_KIB,
        ARGON2_T_COST,
        ARGON2_P_COST,
        Some(KEY_LEN),
    )
    .map_err(|_| StorageError::KeyDerivation)?;
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);

    let mut output = Zeroizing::new([0u8; KEY_LEN]);
    argon2
        .hash_password_into(password.as_bytes(), salt, &mut *output)
        .map_err(|_| StorageError::KeyDerivation)?;
    Ok(output)
}

fn encrypt_seed_bytes(
    key: &Zeroizing<[u8; KEY_LEN]>,
    nonce: &[u8; NONCE_LEN],
    seed: &Zeroizing<Vec<u8>>,
) -> Result<Vec<u8>, StorageError> {
    let cipher = Aes256Gcm::new(GenericArray::from_slice(&key[..]));
    cipher
        .encrypt(Nonce::from_slice(nonce), seed.as_slice())
        .map_err(|_| StorageError::Encrypt)
}

fn decrypt_seed_bytes(
    key: &Zeroizing<[u8; KEY_LEN]>,
    nonce: &[u8; NONCE_LEN],
    envelope: &[u8],
) -> Result<Zeroizing<Vec<u8>>, StorageError> {
    let cipher = Aes256Gcm::new(GenericArray::from_slice(&key[..]));
    let plaintext = cipher
        .decrypt(Nonce::from_slice(nonce), envelope)
        .map_err(|_| StorageError::Decrypt)?;
    Ok(Zeroizing::new(plaintext))
}

fn config_path() -> Result<PathBuf, StorageError> {
    Ok(app_dir()?.join(CONFIG_FILE_NAME))
}

fn secrets_path() -> Result<PathBuf, StorageError> {
    Ok(app_dir()?.join(SECRETS_FILE_NAME))
}

#[cfg(test)]
fn manifest_path() -> Result<PathBuf, StorageError> {
    config_path()
}

#[cfg(test)]
fn settings_path() -> Result<PathBuf, StorageError> {
    config_path()
}

#[cfg(test)]
fn tx_history_path() -> Result<PathBuf, StorageError> {
    config_path()
}

fn app_dir() -> Result<PathBuf, StorageError> {
    let dir = vault_dir();
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn vault_dir() -> PathBuf {
    if let Some(configured) = std::env::var_os(DATA_DIR_ENV).filter(|value| !value.is_empty()) {
        return PathBuf::from(configured);
    }

    PathBuf::from(r"C:\Vaulted")
}

fn legacy_manifest_path() -> Result<PathBuf, StorageError> {
    Ok(app_dir()?.join(LEGACY_MANIFEST_FILE_NAME))
}

fn legacy_settings_path() -> Result<PathBuf, StorageError> {
    Ok(app_dir()?.join(LEGACY_SETTINGS_FILE_NAME))
}

fn legacy_tx_history_path() -> Result<PathBuf, StorageError> {
    Ok(app_dir()?.join(LEGACY_TX_HISTORY_FILE_NAME))
}

fn legacy_named_vault_path(wallet_name: &str) -> Result<PathBuf, StorageError> {
    Ok(app_dir()?.join(legacy_wallet_file_name(wallet_name)?))
}

fn legacy_wallet_file_name(wallet_name: &str) -> Result<String, StorageError> {
    let normalized = normalize_wallet_name(wallet_name)?;
    Ok(format!("wallet_{normalized}.enc"))
}

fn normalize_wallet_name(wallet_name: &str) -> Result<String, StorageError> {
    let trimmed = wallet_name.trim();
    if trimmed.is_empty() {
        return Err(StorageError::InvalidWalletName);
    }

    let normalized: String = trimmed
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() {
                character.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();

    let collapsed = normalized
        .split('_')
        .filter(|segment| !segment.is_empty())
        .collect::<Vec<_>>()
        .join("_");

    if collapsed.is_empty() {
        return Err(StorageError::InvalidWalletName);
    }

    Ok(collapsed)
}

fn clone_zeroizing_string(value: &Zeroizing<String>) -> Zeroizing<String> {
    Zeroizing::new(value.as_str().to_owned())
}

fn read_dpapi_json_file<T: for<'de> Deserialize<'de>>(
    path: &Path,
) -> Result<Option<T>, StorageError> {
    match fs::read(path) {
        Ok(bytes) => match dpapi_unprotect(&bytes) {
            Ok(decrypted) => serde_json::from_slice(&decrypted)
                .map(Some)
                .map_err(|_| StorageError::ManifestDeserialize),
            Err(_) => Ok(None),
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(StorageError::Io(error)),
    }
}

fn cleanup_legacy_storage_files() -> Result<(), StorageError> {
    let dir = app_dir()?;
    for legacy_name in [
        LEGACY_VAULT_FILE_NAME,
        LEGACY_MANIFEST_FILE_NAME,
        LEGACY_SETTINGS_FILE_NAME,
        LEGACY_TX_HISTORY_FILE_NAME,
    ] {
        let path = dir.join(legacy_name);
        if path.exists() {
            let _ = fs::remove_file(path);
        }
    }

    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(file_name) = path.file_name().and_then(|value| value.to_str()) else {
                continue;
            };
            if file_name.starts_with("wallet_") && file_name.ends_with(".enc") {
                let _ = fs::remove_file(path);
            }
        }
    }

    Ok(())
}

fn default_enabled_tokens() -> Vec<TokenConfig> {
    [
        ("BTC", "bitcoin", "Bitcoin", "", 8, "native"),
        ("SOL", "solana", "Solana", "", 9, "native"),
        ("ETH", "ethereum", "Ethereum", "", 18, "native"),
        ("LTC", "litecoin", "Litecoin", "", 8, "native"),
        (
            "USDT",
            "tether",
            "Tether",
            "0xdAC17F958D2ee523a2206206994597C13D831ec7",
            6,
            "ethereum",
        ),
        (
            "USDC",
            "usd-coin",
            "USD Coin",
            "0xA0b86991c6218b36c1d19D4a2e9Eb0cE3606eB48",
            6,
            "ethereum",
        ),
        (
            "USDC-SOL",
            "usd-coin",
            "USD Coin (Solana)",
            "EPjFWdd5AufqSSqeM2qN1xzybapC8G4wEGGkZwyTDt1v",
            6,
            "solana",
        ),
        (
            "USDT-SOL",
            "tether",
            "Tether (Solana)",
            "Es9vMFrzaCERmJfrF4H2FYD4cD9VQoGUMY6fDKe9S8w",
            6,
            "solana",
        ),
    ]
    .into_iter()
    .map(
        |(symbol, coingecko_id, name, contract_address, decimals, chain)| TokenConfig {
            symbol: symbol.to_owned(),
            enabled: true,
            coingecko_id: coingecko_id.to_owned(),
            name: name.to_owned(),
            contract_address: contract_address.to_owned(),
            decimals,
            chain: chain.to_owned(),
        },
    )
    .collect()
}

fn default_true() -> bool {
    true
}

#[cfg(test)]
pub(crate) fn test_env_lock() -> &'static std::sync::Mutex<()> {
    static LOCK: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();
    LOCK.get_or_init(|| std::sync::Mutex::new(()))
}

#[cfg(target_os = "windows")]
fn dpapi_protect(plaintext: &[u8]) -> Result<Vec<u8>, StorageError> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: plaintext.len() as u32,
        pbData: plaintext.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };

    let success = unsafe {
        CryptProtectData(
            &input,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if success == 0 {
        return Err(StorageError::Dpapi(last_os_error_code()));
    }

    let blob = unsafe { copy_blob_and_free(&output) };
    Ok(blob)
}

#[cfg(target_os = "windows")]
fn dpapi_unprotect(ciphertext: &[u8]) -> Result<Zeroizing<Vec<u8>>, StorageError> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: ciphertext.len() as u32,
        pbData: ciphertext.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };

    let success = unsafe {
        CryptUnprotectData(
            &input,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if success == 0 {
        return Err(StorageError::Dpapi(last_os_error_code()));
    }

    let blob = unsafe { copy_blob_and_free(&output) };
    Ok(Zeroizing::new(blob))
}

#[cfg(target_os = "windows")]
unsafe fn copy_blob_and_free(blob: &CRYPT_INTEGER_BLOB) -> Vec<u8> {
    let bytes = unsafe { std::slice::from_raw_parts(blob.pbData, blob.cbData as usize) }.to_vec();
    unsafe { LocalFree(blob.pbData as *mut c_void) };
    bytes
}

#[cfg(target_os = "windows")]
fn last_os_error_code() -> u32 {
    std::io::Error::last_os_error()
        .raw_os_error()
        .unwrap_or_default() as u32
}

#[cfg(not(target_os = "windows"))]
fn dpapi_protect(_plaintext: &[u8]) -> Result<Vec<u8>, StorageError> {
    Err(StorageError::Dpapi(0))
}

#[cfg(not(target_os = "windows"))]
fn dpapi_unprotect(_ciphertext: &[u8]) -> Result<Zeroizing<Vec<u8>>, StorageError> {
    Err(StorageError::Dpapi(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unique_test_path(name: &str) -> PathBuf {
        let unique = format!(
            "{name}-{}-{}.enc",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        std::env::temp_dir().join("vaulted-tests").join(unique)
    }

    fn unique_test_dir(name: &str) -> PathBuf {
        let unique = format!(
            "{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        std::env::temp_dir()
            .join("vaulted-storage-tests")
            .join(unique)
    }

    fn with_test_data_dir<T>(name: &str, test: impl FnOnce() -> T) -> T {
        let _guard = test_env_lock()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let path = unique_test_dir(name);
        fs::create_dir_all(&path).unwrap();
        let previous = std::env::var_os(DATA_DIR_ENV);
        unsafe { std::env::set_var(DATA_DIR_ENV, &path) };

        let result = test();

        match previous {
            Some(value) => unsafe { std::env::set_var(DATA_DIR_ENV, value) },
            None => unsafe { std::env::remove_var(DATA_DIR_ENV) },
        }
        let _ = fs::remove_dir_all(path);
        result
    }

    #[test]
    fn encrypt_decrypt_roundtrip_known_seed() {
        let path = unique_test_path("roundtrip");
        let seed = Zeroizing::new(vec![0x42; 32]);
        let password = Zeroizing::new("correct horse battery staple".to_owned());

        encrypt_seed_to_path(&path, seed, password).unwrap();

        let decrypted = decrypt_seed_from_path(
            &path,
            Zeroizing::new("correct horse battery staple".to_owned()),
        )
        .unwrap();
        assert_eq!(&*decrypted, &vec![0x42; 32]);

        let _ = fs::remove_file(path);
    }

    #[test]
    fn wrong_password_returns_err() {
        let path = unique_test_path("wrong-password");
        let seed = Zeroizing::new(b"known test seed material".to_vec());
        let password = Zeroizing::new("top secret".to_owned());

        encrypt_seed_to_path(&path, seed, password).unwrap();

        let result = decrypt_seed_from_path(&path, Zeroizing::new("wrong password".to_owned()));
        assert!(result.is_err());

        let _ = fs::remove_file(path);
    }

    #[test]
    fn named_seed_roundtrip_uses_configured_data_dir() {
        with_test_data_dir("named-roundtrip", || {
            let stored_path = store_master_seed_named(
                Zeroizing::new(vec![0x24; 64]),
                Zeroizing::new("storage-password".to_owned()),
                "Primary Wallet",
            )
            .unwrap();

            assert_eq!(
                stored_path.file_name().and_then(|value| value.to_str()),
                Some(SECRETS_FILE_NAME)
            );
            assert!(stored_path.exists());

            let loaded = load_master_seed_named(
                Zeroizing::new("storage-password".to_owned()),
                "Primary Wallet",
            )
            .unwrap();
            assert_eq!(&*loaded, &vec![0x24; 64]);
        });
    }

    #[test]
    fn change_password_reencrypts_config_and_secrets() {
        with_test_data_dir("change-password", || {
            store_master_seed_named(
                Zeroizing::new(vec![0x42; 64]),
                Zeroizing::new("old-password".to_owned()),
                "Primary Wallet",
            )
            .unwrap();
            save_app_settings(
                &AppSettings {
                    idle_timeout_minutes: 15,
                    ..AppSettings::default()
                },
                Zeroizing::new("old-password".to_owned()),
            )
            .unwrap();

            change_password(
                Zeroizing::new("old-password".to_owned()),
                Zeroizing::new("new-password".to_owned()),
            )
            .unwrap();

            assert!(!verify_password(Zeroizing::new("old-password".to_owned())).unwrap());
            assert!(verify_password(Zeroizing::new("new-password".to_owned())).unwrap());
            let loaded =
                load_master_seed_named(Zeroizing::new("new-password".to_owned()), "Primary Wallet")
                    .unwrap();
            assert_eq!(&*loaded, &vec![0x42; 64]);
            let settings = load_app_settings(Zeroizing::new("new-password".to_owned())).unwrap();
            assert_eq!(settings.idle_timeout_minutes, 15);
        });
    }

    #[test]
    fn malformed_vault_file_returns_invalid_format() {
        let path = unique_test_path("malformed");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, [0u8; 8]).unwrap();

        let result = decrypt_seed_from_path(&path, Zeroizing::new("pw".to_owned()));
        assert!(matches!(result, Err(StorageError::InvalidFormat)));

        let _ = fs::remove_file(path);
    }

    #[test]
    fn corrupted_manifest_fails_closed() {
        with_test_data_dir("corrupt-manifest", || {
            let path = manifest_path().unwrap();
            fs::write(path, b"definitely not dpapi").unwrap();

            let manifest = load_wallet_manifest(Zeroizing::new("pw".to_owned()));
            assert!(matches!(manifest, Err(StorageError::Decrypt)));
        });
    }

    #[test]
    fn corrupted_settings_fail_closed() {
        with_test_data_dir("corrupt-settings", || {
            let path = settings_path().unwrap();
            fs::write(path, b"broken settings").unwrap();

            let settings = load_app_settings(Zeroizing::new("pw".to_owned()));
            assert!(matches!(settings, Err(StorageError::Decrypt)));
        });
    }

    #[test]
    fn corrupted_tx_history_fails_closed() {
        with_test_data_dir("corrupt-history", || {
            let path = tx_history_path().unwrap();
            fs::write(path, b"broken tx history").unwrap();

            let history = load_tx_history(Zeroizing::new("pw".to_owned()));
            assert!(matches!(history, Err(StorageError::Decrypt)));
        });
    }

    #[test]
    fn wrong_password_cannot_overwrite_settings() {
        with_test_data_dir("wrong-password-settings-save", || {
            save_app_settings(
                &AppSettings {
                    idle_timeout_minutes: 15,
                    ..AppSettings::default()
                },
                Zeroizing::new("correct-password".to_owned()),
            )
            .unwrap();

            let result = save_app_settings(
                &AppSettings {
                    idle_timeout_minutes: 30,
                    ..AppSettings::default()
                },
                Zeroizing::new("wrong-password".to_owned()),
            );
            assert!(matches!(result, Err(StorageError::Decrypt)));

            let loaded = load_app_settings(Zeroizing::new("correct-password".to_owned())).unwrap();
            assert_eq!(loaded.idle_timeout_minutes, 15);
        });
    }

    #[test]
    fn wrong_password_cannot_overwrite_tx_history() {
        with_test_data_dir("wrong-password-history-save", || {
            save_tx_history(
                &TransactionHistory {
                    transactions: vec![Transaction {
                        tx_type: "sent".to_owned(),
                        symbol: "BTC".to_owned(),
                        amount: "0.1".to_owned(),
                        address: "recipient".to_owned(),
                        timestamp: 1,
                        tx_id: "original".to_owned(),
                        fee: "0.0001".to_owned(),
                        status: "pending".to_owned(),
                        network: "Bitcoin".to_owned(),
                        label: None,
                        fiat_value_at_time: None,
                        cost_basis_fiat: None,
                    }],
                },
                Zeroizing::new("correct-password".to_owned()),
            )
            .unwrap();

            let result = save_tx_history(
                &TransactionHistory::default(),
                Zeroizing::new("wrong-password".to_owned()),
            );
            assert!(matches!(result, Err(StorageError::Decrypt)));

            let loaded = load_tx_history(Zeroizing::new("correct-password".to_owned())).unwrap();
            assert_eq!(loaded.transactions.len(), 1);
            assert_eq!(loaded.transactions[0].tx_id, "original");
        });
    }

    #[test]
    fn transactions_to_csv_escapes_fields_and_keeps_koinly_columns() {
        let tx = Transaction {
            tx_type: "sent".to_owned(),
            symbol: "BTC".to_owned(),
            amount: "0.1".to_owned(),
            address: "label, with comma".to_owned(),
            timestamp: 1_700_000_000,
            tx_id: "abc\"123".to_owned(),
            fee: "0.0001".to_owned(),
            status: "confirmed".to_owned(),
            network: "Bitcoin".to_owned(),
            label: None,
            fiat_value_at_time: None,
            cost_basis_fiat: None,
        };

        let csv = transactions_to_csv(&[tx]);
        assert!(csv.starts_with("date,txid,asset,direction,amount,fee,fiat_value_at_time,label\n"));
        assert!(csv.contains("\"abc\"\"123\""));
        assert!(csv.contains("\"label, with comma\""));
        assert!(csv.contains("BTC,sent,0.1,0.0001"));
    }
}

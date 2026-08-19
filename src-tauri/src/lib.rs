mod commands;
mod net;

use std::path::PathBuf;
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use tauri::{
    image::Image,
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    Manager,
};
use zeroize::Zeroizing;

pub(crate) const VAULTED_DATA_DIR_ENV: &str = "VAULTED_DATA_DIR";
pub(crate) const SOLANA_SIGNATURE_FEE_LAMPORTS: u64 = 5_000;

#[derive(Default)]
pub(crate) struct PendingBackupImport {
    pub(crate) path: Mutex<Option<PathBuf>>,
}

#[derive(Default)]
pub(crate) struct PendingMnemonic {
    pub(crate) phrase: Mutex<Option<Zeroizing<String>>>,
}

pub(crate) struct ZeroizingPassword(Zeroizing<String>);

struct SessionContext {
    token: String,
    password: Zeroizing<String>,
    expires_at: Instant,
}

#[derive(Default)]
pub(crate) struct SessionState {
    inner: Mutex<Option<SessionContext>>,
}

impl SessionState {
    pub(crate) fn start(&self, password: Zeroizing<String>) -> Result<String, String> {
        let mut bytes = [0u8; 32];
        rand::TryRngCore::try_fill_bytes(&mut rand::rngs::OsRng, &mut bytes)
            .map_err(|err| err.to_string())?;
        let token = hex::encode(bytes);
        let context = SessionContext {
            token: token.clone(),
            password,
            expires_at: Instant::now() + Duration::from_secs(30 * 60),
        };
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "session lock poisoned".to_owned())?;
        *guard = Some(context);
        Ok(token)
    }

    pub(crate) fn password_for_token(&self, token: &str) -> Result<Zeroizing<String>, String> {
        let mut guard = self
            .inner
            .lock()
            .map_err(|_| "session lock poisoned".to_owned())?;
        let Some(context) = guard.as_ref() else {
            return Err("session expired; unlock again".to_owned());
        };
        if context.expires_at <= Instant::now() {
            *guard = None;
            return Err("session expired; unlock again".to_owned());
        }
        if context.token != token {
            return Err("invalid session token".to_owned());
        }
        Ok(clone_zeroizing_password(&context.password))
    }

    pub(crate) fn clear(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            *guard = None;
        }
    }
}

impl ZeroizingPassword {
    pub(crate) fn into_inner(self) -> Zeroizing<String> {
        self.0
    }
}

impl<'de> Deserialize<'de> for ZeroizingPassword {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        // Deserialize directly into String, then immediately wrap in Zeroizing
        // so the string is wiped on drop. The intermediate JSON parse buffers
        // owned by serde are still unzeroed, but the long-lived password copy
        // held by the command body is protected.
        let value = String::deserialize(deserializer)?;
        Ok(ZeroizingPassword(Zeroizing::new(value)))
    }
}

pub(crate) fn clone_zeroizing_password(value: &Zeroizing<String>) -> Zeroizing<String> {
    Zeroizing::new(value.as_str().to_owned())
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WalletInfo {
    pub(crate) btc_address: String,
    pub(crate) eth_address: String,
    pub(crate) sol_address: String,
    pub(crate) ltc_address: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WalletEntry {
    pub(crate) name: String,
    pub(crate) vault_file: String,
    pub(crate) btc_address: String,
    pub(crate) eth_address: String,
    pub(crate) sol_address: String,
    pub(crate) ltc_address: String,
    pub(crate) passphrase_protected: bool,
    pub(crate) address_type: String,
    pub(crate) btc_change_index: u32,
    pub(crate) ltc_change_index: u32,
    pub(crate) watch_only: bool,
    pub(crate) xpub: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TokenConfig {
    pub(crate) symbol: String,
    pub(crate) enabled: bool,
    pub(crate) coingecko_id: String,
    #[serde(default)]
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) contract_address: String,
    #[serde(default)]
    pub(crate) decimals: u8,
    #[serde(default)]
    pub(crate) chain: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AppSettings {
    pub(crate) enabled_tokens: Vec<TokenConfig>,
    pub(crate) screenshot_protection: bool,
    pub(crate) hide_balances: bool,
    #[serde(default = "default_idle_timeout_minutes")]
    pub(crate) idle_timeout_minutes: u32,
    #[serde(default)]
    pub(crate) custom_rpc: CustomRpcSettings,
    #[serde(default)]
    pub(crate) socks5_proxy_url: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CustomRpcSettings {
    #[serde(default)]
    pub(crate) btc_rpc_url: String,
    #[serde(default)]
    pub(crate) eth_rpc_url: String,
    #[serde(default)]
    pub(crate) sol_rpc_url: String,
    #[serde(default)]
    pub(crate) ltc_rpc_url: String,
}

fn default_idle_timeout_minutes() -> u32 {
    5
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UtxoInput {
    pub(crate) txid: String,
    pub(crate) vout: u32,
    pub(crate) value_sat: u64,
    pub(crate) script_pubkey_hex: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Utxo {
    pub(crate) txid: String,
    pub(crate) vout: u32,
    pub(crate) value: u64,
    #[serde(default)]
    pub(crate) address: Option<String>,
    #[serde(default)]
    pub(crate) confirmations: u64,
    #[serde(default)]
    pub(crate) label: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UtxoRef {
    pub(crate) txid: String,
    pub(crate) vout: u32,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EthTxInput {
    pub(crate) nonce: u64,
    pub(crate) gas_limit: u64,
    pub(crate) max_priority_fee_per_gas: String,
    pub(crate) max_fee_per_gas: String,
    pub(crate) recipient: String,
    pub(crate) value_wei: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EthTxParams {
    pub(crate) nonce: u64,
    pub(crate) gas_price_wei: u64,
    pub(crate) chain_id: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SendLimits {
    pub(crate) symbol: String,
    pub(crate) balance_smallest: String,
    pub(crate) max_spendable_smallest: String,
    pub(crate) fee_smallest: String,
    pub(crate) fee_asset_symbol: String,
    pub(crate) reserve_smallest: String,
    pub(crate) decimals: u32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BtcFeeTiers {
    pub(crate) fast: u64,
    pub(crate) medium: u64,
    pub(crate) slow: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EthFeeTier {
    pub(crate) tip: String,
    pub(crate) cap: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EthFeeTiers {
    pub(crate) fast: EthFeeTier,
    pub(crate) medium: EthFeeTier,
    pub(crate) slow: EthFeeTier,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SolPriorityFeeTiers {
    pub(crate) fast: u64,
    pub(crate) medium: u64,
    pub(crate) slow: u64,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SwapQuote {
    pub(crate) rate: f64,
    pub(crate) estimated_receive: f64,
    pub(crate) min_amount: f64,
    pub(crate) max_amount: f64,
    pub(crate) from_symbol: String,
    pub(crate) to_symbol: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SwapOrder {
    pub(crate) id: String,
    pub(crate) deposit_address: String,
    pub(crate) deposit_amount: String,
    pub(crate) settle_amount: String,
    pub(crate) expires_at: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SwapBroadcastRequest {
    pub(crate) from_symbol: String,
    pub(crate) session_token: String,
    pub(crate) recipient: String,
    pub(crate) amount: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Transaction {
    pub(crate) tx_type: String,
    pub(crate) symbol: String,
    pub(crate) amount: String,
    pub(crate) address: String,
    pub(crate) timestamp: u64,
    pub(crate) tx_id: String,
    pub(crate) fee: String,
    pub(crate) status: String,
    pub(crate) network: String,
    #[serde(default)]
    pub(crate) label: Option<String>,
    #[serde(default)]
    pub(crate) fiat_value_at_time: Option<String>,
    #[serde(default)]
    pub(crate) cost_basis_fiat: Option<f64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PnlAssetSummary {
    pub(crate) symbol: String,
    pub(crate) total_in: f64,
    pub(crate) total_out: f64,
    pub(crate) avg_buy_price: f64,
    pub(crate) current_price: f64,
    pub(crate) realized_pnl: f64,
    pub(crate) unrealized_pnl: f64,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AddressBookEntry {
    pub(crate) label: String,
    pub(crate) address: String,
    pub(crate) symbol: String,
}

pub(crate) fn eth_decimal_to_wei_string(amount: &str) -> Result<String, String> {
    let value = amount.trim();
    if value.is_empty() {
        return Ok("0".to_owned());
    }

    let mut parts = value.split('.');
    let whole = parts.next().unwrap_or("0");
    let fractional = parts.next().unwrap_or("");
    if parts.next().is_some() {
        return Err("invalid decimal amount".to_owned());
    }

    let whole_value = whole
        .parse::<u128>()
        .map_err(|_| "invalid whole amount".to_owned())?;
    let mut fractional_padded = fractional.to_owned();
    while fractional_padded.len() < 18 {
        fractional_padded.push('0');
    }
    fractional_padded.truncate(18);
    let fractional_value = if fractional_padded.is_empty() {
        0
    } else {
        fractional_padded
            .parse::<u128>()
            .map_err(|_| "invalid fractional amount".to_owned())?
    };

    Ok((whole_value * 10u128.pow(18) + fractional_value).to_string())
}

pub(crate) fn decimal_to_scaled_u128(amount: &str, decimals: u32) -> Result<u128, String> {
    let value = amount.trim();
    if value.is_empty() {
        return Ok(0);
    }

    let mut parts = value.split('.');
    let whole = parts.next().unwrap_or("0");
    let fractional = parts.next().unwrap_or("");
    if parts.next().is_some() {
        return Err("invalid decimal amount".to_owned());
    }

    let whole_value = whole
        .parse::<u128>()
        .map_err(|_| "invalid whole amount".to_owned())?;
    let mut fractional_padded = fractional.to_owned();
    while fractional_padded.len() < decimals as usize {
        fractional_padded.push('0');
    }
    fractional_padded.truncate(decimals as usize);
    let fractional_value = if fractional_padded.is_empty() {
        0
    } else {
        fractional_padded
            .parse::<u128>()
            .map_err(|_| "invalid fractional amount".to_owned())?
    };

    Ok(whole_value * 10u128.pow(decimals) + fractional_value)
}

pub(crate) fn sol_decimal_to_lamports(amount: &str) -> Result<u64, String> {
    let scaled = decimal_to_scaled_u128(amount, 9)?;
    u64::try_from(scaled).map_err(|_| "SOL amount too large".to_owned())
}

pub(crate) fn ltc_decimal_to_satoshi(amount: &str) -> Result<u64, String> {
    let scaled = decimal_to_scaled_u128(amount, 8)?;
    u64::try_from(scaled).map_err(|_| "LTC amount too large".to_owned())
}

pub(crate) fn erc20_decimal_to_smallest(amount: &str, decimals: u32) -> Result<u128, String> {
    decimal_to_scaled_u128(amount, decimals)
}

pub(crate) fn chrono_like_timestamp() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    now.to_string()
}

pub(crate) fn vaulted_data_dir() -> std::path::PathBuf {
    if let Some(value) = std::env::var_os(VAULTED_DATA_DIR_ENV).filter(|value| !value.is_empty()) {
        return std::path::PathBuf::from(value);
    }

    std::path::PathBuf::from(r"C:\Vaulted")
}

fn app_local_runtime_dir() -> Option<std::path::PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .filter(|value| !value.is_empty())
        .map(std::path::PathBuf::from)
        .map(|path| path.join("com.vaulted.app"))
}

fn clear_native_runtime_artifacts() {
    let Some(base_dir) = app_local_runtime_dir() else {
        return;
    };

    for entry in ["EBWebView", "logs"] {
        let path = base_dir.join(entry);
        if path.exists() {
            let _ = std::fs::remove_dir_all(path);
        }
    }
}

pub(crate) fn map_wallet_info(info: vaulted_core::WalletInfo) -> WalletInfo {
    WalletInfo {
        btc_address: info.btc_address,
        eth_address: info.eth_address,
        sol_address: info.sol_address,
        ltc_address: info.ltc_address,
    }
}

pub(crate) fn map_wallet_entry(entry: vaulted_core::storage::WalletEntry) -> WalletEntry {
    WalletEntry {
        name: entry.name,
        vault_file: entry.vault_file,
        btc_address: entry.btc_address,
        eth_address: entry.eth_address,
        sol_address: entry.sol_address,
        ltc_address: entry.ltc_address,
        passphrase_protected: entry.passphrase_protected,
        address_type: entry.address_type,
        btc_change_index: entry.btc_change_index,
        ltc_change_index: entry.ltc_change_index,
        watch_only: entry.watch_only,
        xpub: entry.xpub,
    }
}

pub(crate) fn map_token_config(token: vaulted_core::storage::TokenConfig) -> TokenConfig {
    TokenConfig {
        symbol: token.symbol,
        enabled: token.enabled,
        coingecko_id: token.coingecko_id,
        name: token.name,
        contract_address: token.contract_address,
        decimals: token.decimals,
        chain: token.chain,
    }
}

pub(crate) fn map_app_settings(settings: vaulted_core::storage::AppSettings) -> AppSettings {
    AppSettings {
        enabled_tokens: settings
            .enabled_tokens
            .into_iter()
            .map(map_token_config)
            .collect(),
        screenshot_protection: settings.screenshot_protection,
        hide_balances: settings.hide_balances,
        idle_timeout_minutes: settings.idle_timeout_minutes,
        custom_rpc: CustomRpcSettings {
            btc_rpc_url: settings.custom_rpc.btc_rpc_url,
            eth_rpc_url: settings.custom_rpc.eth_rpc_url,
            sol_rpc_url: settings.custom_rpc.sol_rpc_url,
            ltc_rpc_url: settings.custom_rpc.ltc_rpc_url,
        },
        socks5_proxy_url: settings.socks5_proxy_url,
    }
}

pub(crate) fn map_transaction(tx: vaulted_core::storage::Transaction) -> Transaction {
    Transaction {
        tx_type: tx.tx_type,
        symbol: tx.symbol,
        amount: tx.amount,
        address: tx.address,
        timestamp: tx.timestamp,
        tx_id: tx.tx_id,
        fee: tx.fee,
        status: tx.status,
        network: tx.network,
        label: tx.label,
        fiat_value_at_time: tx.fiat_value_at_time,
        cost_basis_fiat: tx.cost_basis_fiat,
    }
}

pub(crate) fn persist_transaction(
    tx: Transaction,
    password: Zeroizing<String>,
) -> Result<(), String> {
    let mut history = vaulted_core::storage::load_tx_history(clone_zeroizing_password(&password))
        .map_err(|err| err.to_string())?;
    history.transactions.insert(
        0,
        vaulted_core::storage::Transaction {
            tx_type: tx.tx_type,
            symbol: tx.symbol,
            amount: tx.amount,
            address: tx.address,
            timestamp: tx.timestamp,
            tx_id: tx.tx_id,
            fee: tx.fee,
            status: tx.status,
            network: tx.network,
            label: tx.label,
            fiat_value_at_time: tx.fiat_value_at_time,
            cost_basis_fiat: tx.cost_basis_fiat,
        },
    );
    vaulted_core::storage::save_tx_history(&history, password).map_err(|err| err.to_string())
}

pub(crate) fn unix_timestamp() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    clear_native_runtime_artifacts();

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_shell::init())
        .manage(PendingBackupImport::default())
        .manage(PendingMnemonic::default())
        .manage(SessionState::default())
        .setup(|app| {
            let _main_window = app
                .get_webview_window("main")
                .ok_or_else(|| "main window not found".to_string())?;

            let quit = MenuItem::with_id(app, "quit", "Close Vaulted", true, None::<&str>)?;
            let tray_menu = Menu::with_items(app, &[&quit])?;
            let tray_icon = image::load_from_memory(include_bytes!("../icons/32x32.png"))
                .map(|decoded| {
                    let img = decoded.into_rgba8();
                    let (width, height) = img.dimensions();

                    let mut min_x = width;
                    let mut min_y = height;
                    let mut max_x = 0u32;
                    let mut max_y = 0u32;

                    for y in 0..height {
                        for x in 0..width {
                            let pixel = img.get_pixel(x, y);
                            if pixel[3] > 10 {
                                min_x = min_x.min(x);
                                min_y = min_y.min(y);
                                max_x = max_x.max(x);
                                max_y = max_y.max(y);
                            }
                        }
                    }

                    let scaled = if max_x >= min_x && max_y >= min_y {
                        let cropped = image::imageops::crop_imm(
                            &img,
                            min_x,
                            min_y,
                            max_x - min_x + 1,
                            max_y - min_y + 1,
                        )
                        .to_image();

                        image::imageops::resize(
                            &cropped,
                            64,
                            64,
                            image::imageops::FilterType::Lanczos3,
                        )
                    } else {
                        image::imageops::resize(&img, 64, 64, image::imageops::FilterType::Lanczos3)
                    };

                    Image::new_owned(scaled.into_raw(), 64, 64)
                })
                .or_else(|_| {
                    app.default_window_icon().cloned().ok_or_else(|| {
                        image::ImageError::IoError(std::io::Error::other(
                            "default window icon not found",
                        ))
                    })
                })
                .map_err(|err| err.to_string())?;

            TrayIconBuilder::new()
                .icon(tray_icon)
                .icon_as_template(false)
                .show_menu_on_left_click(false)
                .menu(&tray_menu)
                .on_menu_event(|app, event| {
                    if event.id().as_ref() == "quit" {
                        app.exit(0);
                    }
                })
                .on_tray_icon_event(move |tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        let app = tray.app_handle();
                        if let Some(window) = app.get_webview_window("main") {
                            match window.is_visible() {
                                Ok(true) => {
                                    use tauri::Emitter;
                                    let _ = window.emit("wallet-lock", ());
                                    let _ = window.hide();
                                }
                                Ok(false) | Err(_) => {
                                    let _ = commands::tray::position_window_bottom_right(&window);
                                    let _ = window.show();
                                    let _ = window.set_focus();
                                }
                            }
                        }
                    }
                })
                .build(app)?;

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::wallet::create_wallet,
            commands::wallet::reveal_pending_mnemonic,
            commands::wallet::clear_pending_mnemonic,
            commands::wallet::restore_wallet,
            commands::wallet::import_watch_only_wallet,
            commands::wallet::get_addresses,
            commands::wallet::get_all_wallets,
            commands::wallet::get_wallet_addresses_cached,
            commands::wallet::has_local_account_files,
            commands::wallet::get_token_config,
            commands::wallet::save_token_config,
            commands::wallet::get_app_settings,
            commands::wallet::save_app_settings_cmd,
            commands::wallet::save_app_settings_with_session,
            commands::wallet::start_wallet_session,
            commands::wallet::clear_wallet_session,
            commands::wallet::test_network_connection,
            commands::wallet::add_custom_token,
            commands::wallet::verify_password,
            commands::wallet::change_password,
            commands::wallet::switch_wallet,
            commands::price::fetch_prices,
            commands::rpc::fetch_balances,
            commands::rpc::get_erc20_balance,
            commands::rpc::get_spl_balance,
            commands::rpc::sign_and_send_spl_transfer,
            commands::rpc::get_send_limits,
            commands::rpc::resolve_ens,
            commands::rpc::resolve_sns,
            commands::rpc::get_btc_fee_tiers,
            commands::rpc::get_eth_fee_tiers,
            commands::rpc::get_sol_priority_fee_tiers,
            commands::rpc::fetch_recent_transactions,
            commands::wallet::get_tx_history,
            commands::wallet::get_pnl_summary,
            commands::wallet::generate_slip39_shares,
            commands::wallet::restore_from_slip39,
            commands::wallet::get_ledger_status,
            commands::wallet::sign_with_ledger,
            commands::wallet::export_transactions_csv,
            commands::wallet::set_tx_label,
            commands::wallet::get_address_book,
            commands::wallet::add_address_book_entry,
            commands::wallet::delete_address_book_entry,
            commands::wallet::validate_eth_address,
            commands::wallet::add_transaction,
            commands::rpc::fetch_btc_utxos,
            commands::rpc::get_utxos,
            commands::rpc::set_utxo_label,
            commands::rpc::fetch_btc_fee,
            commands::rpc::fetch_eth_tx_params,
            commands::swap::fetch_swap_quote,
            commands::swap::create_swap_order,
            commands::swap::get_swap_status,
            commands::swap::broadcast_swap_deposit,
            commands::rpc::broadcast_sol_tx,
            commands::rpc::broadcast_ltc_tx,
            commands::rpc::broadcast_eth_erc20_tx,
            commands::rpc::broadcast_btc_tx,
            commands::rpc::bump_btc_fee,
            commands::rpc::cpfp_btc_tx,
            commands::rpc::broadcast_eth_tx,
            commands::wallet::sign_bitcoin,
            commands::wallet::sign_ethereum,
            commands::price::fetch_chart,
            commands::backup::export_encrypted_phrase,
            commands::backup::restore_wallet_from_encrypted_backup,
            commands::backup::open_file_dialog,
            commands::tray::generate_qr_svg,
            commands::swap::open_external_swap,
            commands::swap::open_external_transaction,
            commands::wallet::set_screen_protection,
            commands::wallet::lock_wallet
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::backup::{
        decrypt_backup_blob, encrypt_backup_blob_with_materials, BACKUP_NONCE_LEN, BACKUP_SALT_LEN,
    };
    use crate::commands::swap::validate_external_swap_url;
    use crate::commands::wallet::{validate_rpc_url, validate_socks5_proxy_url};

    #[test]
    fn decimal_scaling_helpers_reject_invalid_precision_and_scale_correctly() {
        assert_eq!(decimal_to_scaled_u128("1.25", 6).unwrap(), 1_250_000);
        assert_eq!(sol_decimal_to_lamports("0.000000001").unwrap(), 1);
        assert_eq!(ltc_decimal_to_satoshi("0.00000001").unwrap(), 1);
        assert_eq!(erc20_decimal_to_smallest("2.5", 6).unwrap(), 2_500_000);
        assert!(decimal_to_scaled_u128("1.2.3", 6).is_err());
    }

    #[test]
    fn external_swap_url_validation_is_strict() {
        assert!(validate_external_swap_url("https://sideshift.ai/shift").is_ok());
        assert!(validate_external_swap_url("https://www.sideshift.ai/shift").is_ok());
        assert!(validate_external_swap_url("http://sideshift.ai/shift").is_err());
        assert!(validate_external_swap_url("https://example.com/shift").is_err());
    }

    #[test]
    fn rpc_and_proxy_url_validation_is_strict() {
        assert!(validate_rpc_url("").is_ok());
        assert!(validate_rpc_url("https://mempool.space/api").is_ok());
        assert!(validate_rpc_url("http://localhost:3000").is_ok());
        assert!(validate_rpc_url("http://127.0.0.1:3000").is_ok());
        assert!(validate_rpc_url("http://[::1]:3000").is_ok());
        assert!(validate_rpc_url("http://localhost.evil.com").is_err());
        assert!(validate_rpc_url("http://example.com").is_err());

        assert!(validate_socks5_proxy_url(None).is_ok());
        assert!(validate_socks5_proxy_url(Some("socks5://127.0.0.1:9050")).is_ok());
        assert!(validate_socks5_proxy_url(Some("socks5h://localhost:9050")).is_ok());
        assert!(validate_socks5_proxy_url(Some("http://127.0.0.1:9050")).is_err());
        assert!(validate_socks5_proxy_url(Some("socks5://")).is_err());
    }

    #[test]
    fn backup_blob_roundtrip_restores_phrase_and_wallet_name() {
        let encrypted = encrypt_backup_blob_with_materials(
            &Zeroizing::new(
                "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about"
                    .to_owned(),
            ),
            "Primary Wallet",
            &Zeroizing::new("1234".to_owned()),
            [7u8; BACKUP_SALT_LEN],
            [9u8; BACKUP_NONCE_LEN],
        )
        .unwrap();

        let (phrase, wallet_name) =
            decrypt_backup_blob(&encrypted, Zeroizing::new("1234".to_owned())).unwrap();
        assert_eq!(
            phrase,
            "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about"
        );
        assert_eq!(wallet_name.as_deref(), Some("Primary Wallet"));
    }

    #[test]
    fn backup_blob_rejects_wrong_pin_and_truncated_data() {
        let encrypted = encrypt_backup_blob_with_materials(
            &Zeroizing::new("test phrase".to_owned()),
            "Main Wallet",
            &Zeroizing::new("9876".to_owned()),
            [1u8; BACKUP_SALT_LEN],
            [2u8; BACKUP_NONCE_LEN],
        )
        .unwrap();

        assert!(decrypt_backup_blob(&encrypted, Zeroizing::new("0000".to_owned())).is_err());
        assert!(decrypt_backup_blob(&encrypted[..20], Zeroizing::new("9876".to_owned())).is_err());
    }

    #[test]
    fn backup_blob_rejects_unbounded_kdf_parameters() {
        let mut encrypted = encrypt_backup_blob_with_materials(
            &Zeroizing::new("test phrase".to_owned()),
            "Main Wallet",
            &Zeroizing::new("9876".to_owned()),
            [1u8; BACKUP_SALT_LEN],
            [2u8; BACKUP_NONCE_LEN],
        )
        .unwrap();
        encrypted[8..12].copy_from_slice(&u32::MAX.to_le_bytes());

        let error = decrypt_backup_blob(&encrypted, Zeroizing::new("9876".to_owned())).unwrap_err();
        assert!(error.contains("memory cost"));
    }
}

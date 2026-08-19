use serde::{Deserialize, Serialize};
use tauri::Emitter;
use zeroize::Zeroizing;

use crate::net::parse_u128_field;
use crate::{
    map_app_settings, map_token_config, map_transaction, map_wallet_entry, map_wallet_info,
    persist_transaction, AddressBookEntry, AppSettings, EthTxInput, PendingMnemonic,
    PnlAssetSummary, SessionState, TokenConfig, Transaction, UtxoInput, WalletEntry, WalletInfo,
    ZeroizingPassword,
};
use std::collections::{HashMap, VecDeque};

fn require_native_confirmation(
    app_handle: tauri::AppHandle,
    title: &str,
    message: String,
    confirm_label: &str,
    cancelled_message: &str,
) -> Result<(), String> {
    use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

    let title = title.to_owned();
    let confirm_label = confirm_label.to_owned();
    let cancelled_message = cancelled_message.to_owned();
    let confirmed = std::thread::spawn(move || {
        app_handle
            .dialog()
            .message(message)
            .title(title)
            .kind(MessageDialogKind::Warning)
            .buttons(MessageDialogButtons::OkCancelCustom(
                confirm_label,
                "Cancel".to_owned(),
            ))
            .blocking_show()
    })
    .join()
    .map_err(|_| "native confirmation failed".to_owned())?;
    if confirmed {
        Ok(())
    } else {
        Err(cancelled_message)
    }
}

fn require_native_signing_confirmation(
    app_handle: tauri::AppHandle,
    title: &str,
    message: String,
) -> Result<(), String> {
    require_native_confirmation(app_handle, title, message, "Sign", "signing cancelled")
}

async fn eth_call(to: &str, data: &str, settings: &AppSettings) -> Result<String, String> {
    let client = crate::net::http_client();
    let eth_rpc_url = crate::net::get_rpc_url("ETH", settings);
    let response: serde_json::Value = client
        .post(eth_rpc_url)
        .header("Accept", "application/json")
        .json(&serde_json::json!({
            "jsonrpc": "2.0",
            "method": "eth_call",
            "params": [{ "to": to, "data": data }, "latest"],
            "id": 1,
        }))
        .send()
        .await
        .map_err(|err| err.to_string())?
        .json()
        .await
        .map_err(|err| err.to_string())?;
    if let Some(error) = response.get("error") {
        return Err(error.to_string());
    }
    response["result"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| "missing eth_call result".to_owned())
}

fn decode_erc20_string(result: &str) -> String {
    let hex = result.trim_start_matches("0x");
    let bytes = hex::decode(hex).unwrap_or_default();
    if bytes.len() >= 96 {
        let len = usize::from(*bytes.get(63).unwrap_or(&0));
        let start = 64;
        let end = (start + len).min(bytes.len());
        return String::from_utf8_lossy(&bytes[start..end])
            .trim_matches(char::from(0))
            .to_owned();
    }
    String::from_utf8_lossy(&bytes)
        .trim_matches(char::from(0))
        .to_owned()
}

fn decode_erc20_u8(result: &str) -> u8 {
    u8::from_str_radix(result.trim_start_matches("0x").trim_start_matches('0'), 16).unwrap_or(18)
}

fn sanitize_token_symbol(value: &str) -> Result<String, String> {
    let symbol = value
        .trim()
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'))
        .take(24)
        .collect::<String>()
        .to_uppercase();
    if symbol.is_empty() {
        Err("token symbol is empty".to_owned())
    } else {
        Ok(symbol)
    }
}

fn sanitize_token_name(value: &str, fallback_symbol: &str) -> String {
    let name = value
        .trim()
        .chars()
        .filter(|ch| !ch.is_control() && !matches!(ch, '<' | '>' | '"' | '\'' | '&' | '`'))
        .take(64)
        .collect::<String>();
    if name.is_empty() {
        fallback_symbol.to_owned()
    } else {
        name
    }
}

#[derive(Default, Serialize, Deserialize)]
struct UnlockAttempts {
    failures: u32,
}

fn attempts_path() -> std::path::PathBuf {
    std::env::var("APPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir())
        .join("vaulted")
        .join("unlock_attempts.json")
}

fn load_attempts() -> UnlockAttempts {
    std::fs::read_to_string(attempts_path())
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn save_attempts(attempts: &UnlockAttempts) {
    let path = attempts_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(text) = serde_json::to_string(attempts) {
        let _ = std::fs::write(path, text);
    }
}

#[tauri::command]
pub(crate) async fn create_wallet(
    password: ZeroizingPassword,
    wallet_name: Option<String>,
    passphrase: Option<String>,
    address_type: Option<String>,
    pending: tauri::State<'_, PendingMnemonic>,
    app_handle: tauri::AppHandle,
) -> Result<serde_json::Value, String> {
    let name = wallet_name.unwrap_or_else(|| "Main Wallet".to_string());
    require_native_confirmation(
        app_handle,
        "Confirm wallet creation",
        format!(
            "Create a new encrypted wallet named:\n{}\n\nThis writes new wallet recovery material to local storage.",
            name
        ),
        "Create",
        "wallet creation cancelled",
    )?;
    let zpass = password.into_inner();
    let passphrase = Zeroizing::new(passphrase.unwrap_or_default());

    let result = tauri::async_runtime::spawn_blocking(move || {
        vaulted_core::vaulted_create_wallet_named_with_options(
            zpass,
            &name,
            passphrase.as_str(),
            address_type.as_deref().unwrap_or("legacy"),
        )
    })
    .await
    .map_err(|e| format!("thread error: {}", e))?;

    let wallet = result.map_err(|e| e.to_string())?;

    if let Ok(mut guard) = pending.phrase.lock() {
        *guard = Some(Zeroizing::new(wallet.mnemonic.as_str().to_owned()));
    }

    Ok(serde_json::json!({
      "btcAddress": wallet.btc_address,
      "ethAddress": wallet.eth_address,
      "solAddress": wallet.sol_address,
      "ltcAddress": wallet.ltc_address
    }))
}

#[tauri::command]
pub(crate) fn reveal_pending_mnemonic(
    pending: tauri::State<'_, PendingMnemonic>,
) -> Result<String, String> {
    let mut guard = pending
        .phrase
        .lock()
        .map_err(|_| "pending mnemonic lock poisoned".to_owned())?;
    let phrase = guard
        .take()
        .ok_or_else(|| "no pending mnemonic".to_owned())?;
    Ok(phrase.as_str().to_owned())
}

#[tauri::command]
pub(crate) fn clear_pending_mnemonic(
    pending: tauri::State<'_, PendingMnemonic>,
) -> Result<(), String> {
    if let Ok(mut guard) = pending.phrase.lock() {
        *guard = None;
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn restore_wallet(
    mnemonic: String,
    password: ZeroizingPassword,
    wallet_name: Option<String>,
    passphrase: Option<String>,
    app_handle: tauri::AppHandle,
) -> Result<WalletInfo, String> {
    let zpass = password.into_inner();
    let name = wallet_name.unwrap_or_else(|| "Main Wallet".to_string());
    require_native_confirmation(
        app_handle,
        "Confirm wallet restore",
        format!(
            "Restore recovery material into an encrypted wallet named:\n{}\n\nExisting wallets with the same name will be rejected.",
            name
        ),
        "Restore",
        "wallet restore cancelled",
    )?;
    let passphrase = Zeroizing::new(passphrase.unwrap_or_default());
    let handle = tauri::async_runtime::spawn_blocking(move || {
        let mnemonic = Zeroizing::new(mnemonic);
        vaulted_core::vaulted_restore_wallet_named_with_passphrase(
            mnemonic,
            zpass,
            &name,
            passphrase.as_str(),
        )
        .map(map_wallet_info)
        .map_err(|err| err.to_string())
    });

    match handle.await {
        Ok(result) => result,
        Err(error) => Err(error.to_string()),
    }
}

#[tauri::command]
pub(crate) async fn import_watch_only_wallet(
    xpub: String,
    label: String,
    password: ZeroizingPassword,
) -> Result<WalletInfo, String> {
    let zpass = password.into_inner();
    tauri::async_runtime::spawn_blocking(move || {
        vaulted_core::vaulted_import_watch_only_wallet(xpub, label, zpass)
            .map(map_wallet_info)
            .map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| err.to_string())?
}

#[tauri::command]
pub(crate) async fn get_addresses(password: ZeroizingPassword) -> Result<WalletInfo, String> {
    let zpass = password.into_inner();
    tauri::async_runtime::spawn_blocking(move || {
        vaulted_core::vaulted_get_addresses(zpass)
            .map(map_wallet_info)
            .map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| err.to_string())?
}

#[tauri::command]
pub(crate) async fn get_all_wallets(
    password: ZeroizingPassword,
) -> Result<Vec<WalletEntry>, String> {
    let password = password.into_inner();
    tauri::async_runtime::spawn_blocking(move || {
        vaulted_core::vaulted_get_all_wallets_with_password(password)
            .map(|wallets| wallets.into_iter().map(map_wallet_entry).collect())
            .map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| err.to_string())?
}

#[tauri::command]
pub(crate) async fn get_wallet_addresses_cached(
    password: ZeroizingPassword,
) -> Result<Vec<WalletEntry>, String> {
    get_all_wallets(password).await
}

#[tauri::command]
pub(crate) fn has_local_account_files() -> Result<bool, String> {
    vaulted_core::storage::has_local_account_files().map_err(|err| err.to_string())
}

#[tauri::command]
pub(crate) async fn get_token_config(
    password: ZeroizingPassword,
) -> Result<Vec<TokenConfig>, String> {
    let password = password.into_inner();
    tauri::async_runtime::spawn_blocking(move || {
        vaulted_core::storage::load_token_config(password)
            .map(|tokens| tokens.into_iter().map(map_token_config).collect())
            .map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| err.to_string())?
}

#[tauri::command]
pub(crate) fn save_token_config(
    tokens: Vec<TokenConfig>,
    password: ZeroizingPassword,
) -> Result<(), String> {
    vaulted_core::storage::save_token_config(
        tokens
            .into_iter()
            .map(|token| vaulted_core::storage::TokenConfig {
                symbol: token.symbol,
                enabled: token.enabled,
                coingecko_id: token.coingecko_id,
                name: token.name,
                contract_address: token.contract_address,
                decimals: token.decimals,
                chain: token.chain,
            })
            .collect(),
        password.into_inner(),
    )
    .map_err(|err| err.to_string())
}

#[tauri::command]
pub(crate) async fn get_app_settings(password: ZeroizingPassword) -> Result<AppSettings, String> {
    let password = password.into_inner();
    tauri::async_runtime::spawn_blocking(move || {
        vaulted_core::storage::load_app_settings(password)
            .map(map_app_settings)
            .map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| err.to_string())?
}

#[tauri::command]
pub(crate) fn save_app_settings_cmd(
    password: ZeroizingPassword,
    settings: AppSettings,
) -> Result<(), String> {
    save_app_settings_with_password(password.into_inner(), settings)
}

#[tauri::command]
pub(crate) fn save_app_settings_with_session(
    session_token: String,
    settings: AppSettings,
    session: tauri::State<'_, SessionState>,
) -> Result<(), String> {
    let password = session.password_for_token(&session_token)?;
    save_app_settings_with_password(password, settings)
}

fn save_app_settings_with_password(
    password: Zeroizing<String>,
    settings: AppSettings,
) -> Result<(), String> {
    validate_rpc_url(&settings.custom_rpc.btc_rpc_url)?;
    validate_rpc_url(&settings.custom_rpc.eth_rpc_url)?;
    validate_rpc_url(&settings.custom_rpc.sol_rpc_url)?;
    validate_rpc_url(&settings.custom_rpc.ltc_rpc_url)?;
    validate_socks5_proxy_url(settings.socks5_proxy_url.as_deref())?;
    crate::net::set_socks5_proxy_url(settings.socks5_proxy_url.clone());
    vaulted_core::storage::save_app_settings(
        &vaulted_core::storage::AppSettings {
            enabled_tokens: settings
                .enabled_tokens
                .into_iter()
                .map(|token| vaulted_core::storage::TokenConfig {
                    symbol: token.symbol,
                    enabled: token.enabled,
                    coingecko_id: token.coingecko_id,
                    name: token.name,
                    contract_address: token.contract_address,
                    decimals: token.decimals,
                    chain: token.chain,
                })
                .collect(),
            screenshot_protection: settings.screenshot_protection,
            hide_balances: settings.hide_balances,
            idle_timeout_minutes: settings.idle_timeout_minutes,
            custom_rpc: vaulted_core::storage::CustomRpcSettings {
                btc_rpc_url: settings.custom_rpc.btc_rpc_url,
                eth_rpc_url: settings.custom_rpc.eth_rpc_url,
                sol_rpc_url: settings.custom_rpc.sol_rpc_url,
                ltc_rpc_url: settings.custom_rpc.ltc_rpc_url,
            },
            socks5_proxy_url: settings.socks5_proxy_url,
        },
        password,
    )
    .map_err(|err| err.to_string())
}

pub(crate) fn validate_rpc_url(value: &str) -> Result<(), String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    let url = reqwest::Url::parse(trimmed).map_err(|_| "RPC URL is invalid".to_owned())?;
    match url.scheme() {
        "https" => Ok(()),
        "http" if is_loopback_host(url.host_str()) => Ok(()),
        _ => Err("RPC URL must be https:// or http://localhost/127.0.0.1/[::1]".to_owned()),
    }
}

fn is_loopback_host(host: Option<&str>) -> bool {
    host.map(|value| {
        value.eq_ignore_ascii_case("localhost")
            || value == "127.0.0.1"
            || value == "::1"
            || value == "[::1]"
    })
    .unwrap_or(false)
}

pub(crate) fn validate_socks5_proxy_url(value: Option<&str>) -> Result<(), String> {
    let Some(trimmed) = value.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(());
    };
    let url = reqwest::Url::parse(trimmed).map_err(|_| "SOCKS5 proxy URL is invalid".to_owned())?;
    if !matches!(url.scheme(), "socks5" | "socks5h") {
        return Err("SOCKS5 proxy URL must use socks5:// or socks5h://".to_owned());
    }
    if url.host_str().is_none() {
        return Err("SOCKS5 proxy URL must include a host".to_owned());
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn test_network_connection(
    proxy_url: Option<String>,
    password: Option<ZeroizingPassword>,
) -> Result<(), String> {
    let proxy_was_supplied = proxy_url.is_some();
    let proxy_url = proxy_url
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());
    validate_socks5_proxy_url(proxy_url.as_deref())?;
    let password = password.map(ZeroizingPassword::into_inner);
    if proxy_was_supplied {
        let password = password
            .as_ref()
            .ok_or_else(|| "PIN is required to test or change proxy settings".to_owned())?;
        let verified =
            vaulted_core::storage::verify_password(crate::clone_zeroizing_password(password))
                .map_err(|err| err.to_string())?;
        if !verified {
            return Err("PIN verification failed".to_owned());
        }
        crate::net::set_socks5_proxy_url(proxy_url);
    }
    let settings = password
        .as_ref()
        .and_then(|password| {
            vaulted_core::storage::load_app_settings(crate::clone_zeroizing_password(password))
                .map(map_app_settings)
                .ok()
        })
        .unwrap_or_else(|| map_app_settings(vaulted_core::storage::AppSettings::default()));
    let btc_rpc_url = crate::net::get_rpc_url("BTC", &settings);
    let response = crate::net::http_client()
        .get(format!("{btc_rpc_url}/v1/fees/recommended"))
        .send()
        .await
        .map_err(|err| err.to_string())?;
    if response.status().is_success() {
        Ok(())
    } else {
        Err(format!("connection test failed: {}", response.status()))
    }
}

#[tauri::command]
pub(crate) async fn add_custom_token(
    contract_address: String,
    password: ZeroizingPassword,
) -> Result<TokenConfig, String> {
    vaulted_core::vaulted_validate_eth_address(&contract_address).map_err(|err| err.to_string())?;
    let zpass = password.into_inner();
    let app_settings =
        vaulted_core::storage::load_app_settings(crate::clone_zeroizing_password(&zpass))
            .map(map_app_settings)
            .unwrap_or_else(|_| map_app_settings(vaulted_core::storage::AppSettings::default()));
    let (name_result, symbol_result, decimals_result) = futures::join!(
        eth_call(&contract_address, "0x06fdde03", &app_settings),
        eth_call(&contract_address, "0x95d89b41", &app_settings),
        eth_call(&contract_address, "0x313ce567", &app_settings),
    );
    let symbol = sanitize_token_symbol(&decode_erc20_string(&symbol_result?))?;
    let name = sanitize_token_name(&decode_erc20_string(&name_result?), &symbol);
    let token = TokenConfig {
        symbol,
        name,
        decimals: decode_erc20_u8(&decimals_result?),
        contract_address,
        chain: "ethereum".to_owned(),
        enabled: true,
        coingecko_id: String::new(),
    };

    let mut settings =
        vaulted_core::storage::load_app_settings(crate::clone_zeroizing_password(&zpass))
            .map_err(|err| err.to_string())?;
    if !settings.enabled_tokens.iter().any(|entry| {
        entry
            .contract_address
            .eq_ignore_ascii_case(&token.contract_address)
    }) {
        settings
            .enabled_tokens
            .push(vaulted_core::storage::TokenConfig {
                symbol: token.symbol.clone(),
                enabled: true,
                coingecko_id: String::new(),
                name: token.name.clone(),
                contract_address: token.contract_address.clone(),
                decimals: token.decimals,
                chain: token.chain.clone(),
            });
        vaulted_core::storage::save_app_settings(&settings, zpass)
            .map_err(|err| err.to_string())?;
    }
    Ok(token)
}

#[tauri::command]
pub(crate) async fn verify_password(password: ZeroizingPassword) -> Result<bool, String> {
    let mut attempts = load_attempts();
    let failures = attempts.failures;
    let password = password.into_inner();
    let ok = tauri::async_runtime::spawn_blocking(move || {
        if failures >= 5 {
            let seconds = 2u64.pow((failures - 5).min(6)).min(60);
            std::thread::sleep(std::time::Duration::from_secs(seconds));
        }
        vaulted_core::storage::verify_password(password).map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| err.to_string())??;
    if ok {
        save_attempts(&UnlockAttempts::default());
    } else {
        attempts.failures = attempts.failures.saturating_add(1);
        save_attempts(&attempts);
    }
    Ok(ok)
}

#[tauri::command]
pub(crate) async fn change_password(
    current_password: ZeroizingPassword,
    new_password: ZeroizingPassword,
    session: tauri::State<'_, SessionState>,
    app_handle: tauri::AppHandle,
) -> Result<(), String> {
    require_native_confirmation(
        app_handle,
        "Confirm PIN change",
        "Change the PIN used to decrypt this wallet's local storage.".to_owned(),
        "Change",
        "PIN change cancelled",
    )?;
    let current_password = current_password.into_inner();
    let new_password = new_password.into_inner();
    tauri::async_runtime::spawn_blocking(move || {
        vaulted_core::storage::change_password(current_password, new_password)
            .map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| err.to_string())??;
    session.clear();
    Ok(())
}

#[tauri::command]
pub(crate) async fn start_wallet_session(
    password: ZeroizingPassword,
    session: tauri::State<'_, SessionState>,
) -> Result<String, String> {
    let password = password.into_inner();
    let password_for_verify = crate::clone_zeroizing_password(&password);
    let verified = tauri::async_runtime::spawn_blocking(move || {
        vaulted_core::storage::verify_password(password_for_verify).map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| err.to_string())??;
    if !verified {
        return Err("PIN verification failed".to_owned());
    }
    session.start(password)
}

#[tauri::command]
pub(crate) fn clear_wallet_session(session: tauri::State<'_, SessionState>) -> Result<(), String> {
    session.clear();
    Ok(())
}

#[tauri::command]
pub(crate) async fn switch_wallet(
    wallet_name: String,
    password: ZeroizingPassword,
) -> Result<WalletInfo, String> {
    let zpass = password.into_inner();
    tauri::async_runtime::spawn_blocking(move || {
        vaulted_core::vaulted_switch_wallet_with_password(&wallet_name, zpass)
            .map(map_wallet_info)
            .map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| err.to_string())?
}

#[tauri::command]
pub(crate) fn sign_bitcoin(
    session_token: String,
    utxo: UtxoInput,
    recipient: String,
    amount_sat: u64,
    session: tauri::State<'_, SessionState>,
    app_handle: tauri::AppHandle,
) -> Result<String, String> {
    let password = session.password_for_token(&session_token)?;
    require_native_signing_confirmation(
        app_handle,
        "Confirm Bitcoin signature",
        format!(
            "Sign a BTC spend of {:.8} BTC to:\n{}",
            amount_sat as f64 / 100_000_000.0,
            recipient
        ),
    )?;
    vaulted_core::vaulted_sign_bitcoin(
        password,
        vaulted_core::UtxoInput {
            txid: utxo.txid,
            vout: utxo.vout,
            value_sat: utxo.value_sat,
            script_pubkey_hex: utxo.script_pubkey_hex,
        },
        recipient,
        amount_sat,
    )
    .map_err(|err| err.to_string())
}

#[tauri::command]
pub(crate) fn sign_ethereum(
    session_token: String,
    tx: EthTxInput,
    chain_id: u64,
    session: tauri::State<'_, SessionState>,
    app_handle: tauri::AppHandle,
) -> Result<String, String> {
    let password = session.password_for_token(&session_token)?;
    require_native_signing_confirmation(
        app_handle,
        "Confirm Ethereum signature",
        format!("Sign an Ethereum transaction to:\n{}", tx.recipient.clone()),
    )?;
    vaulted_core::vaulted_sign_ethereum(
        password,
        vaulted_core::EthTxInput {
            nonce: tx.nonce,
            gas_limit: tx.gas_limit,
            max_priority_fee_per_gas: parse_u128_field(
                &tx.max_priority_fee_per_gas,
                "maxPriorityFeePerGas",
            )?,
            max_fee_per_gas: parse_u128_field(&tx.max_fee_per_gas, "maxFeePerGas")?,
            recipient: tx.recipient,
            value_wei: parse_u128_field(&tx.value_wei, "valueWei")?,
        },
        chain_id,
    )
    .map_err(|err| err.to_string())
}

#[tauri::command]
pub(crate) async fn get_tx_history(
    password: ZeroizingPassword,
) -> Result<Vec<Transaction>, String> {
    let password = password.into_inner();
    tauri::async_runtime::spawn_blocking(move || {
        vaulted_core::storage::load_tx_history(password)
            .map(|history| {
                history
                    .transactions
                    .into_iter()
                    .map(map_transaction)
                    .collect()
            })
            .map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| err.to_string())?
}

#[tauri::command]
pub(crate) async fn get_pnl_summary(
    password: ZeroizingPassword,
) -> Result<Vec<PnlAssetSummary>, String> {
    let password = password.into_inner();
    tauri::async_runtime::spawn_blocking(move || {
        let history =
            vaulted_core::storage::load_tx_history(password).map_err(|err| err.to_string())?;
        let mut by_symbol: HashMap<String, Vec<vaulted_core::storage::Transaction>> =
            HashMap::new();
        for tx in history.transactions {
            by_symbol.entry(tx.symbol.clone()).or_default().push(tx);
        }

        let mut summaries = Vec::new();
        for (symbol, mut txs) in by_symbol {
            txs.sort_by_key(|tx| tx.timestamp);
            let mut lots: VecDeque<(f64, f64)> = VecDeque::new();
            let mut total_in = 0.0;
            let mut total_out = 0.0;
            let mut total_cost = 0.0;
            let mut realized_pnl = 0.0;
            let mut current_price = 0.0;

            for tx in txs {
                let amount = tx.amount.parse::<f64>().unwrap_or_default().abs();
                if amount <= 0.0 {
                    continue;
                }
                let fiat = tx
                    .cost_basis_fiat
                    .or_else(|| {
                        tx.fiat_value_at_time
                            .as_deref()
                            .and_then(|value| value.parse::<f64>().ok())
                    })
                    .unwrap_or_default();
                if fiat > 0.0 {
                    current_price = fiat / amount;
                }
                if tx.tx_type == "received" {
                    total_in += amount;
                    total_cost += fiat;
                    lots.push_back((amount, fiat));
                } else if tx.tx_type == "sent" {
                    total_out += amount;
                    let proceeds = fiat;
                    let mut remaining = amount;
                    let mut matched_cost = 0.0;
                    while remaining > 0.0 {
                        let Some((lot_amount, lot_cost)) = lots.pop_front() else {
                            break;
                        };
                        let used = remaining.min(lot_amount);
                        let unit_cost = if lot_amount > 0.0 {
                            lot_cost / lot_amount
                        } else {
                            0.0
                        };
                        matched_cost += used * unit_cost;
                        remaining -= used;
                        if lot_amount > used {
                            lots.push_front((lot_amount - used, lot_cost - (used * unit_cost)));
                        }
                    }
                    realized_pnl += proceeds - matched_cost;
                }
            }

            let remaining_amount: f64 = lots.iter().map(|(amount, _)| *amount).sum();
            let remaining_cost: f64 = lots.iter().map(|(_, cost)| *cost).sum();
            let avg_buy_price = if total_in > 0.0 {
                total_cost / total_in
            } else {
                0.0
            };
            let unrealized_pnl = (remaining_amount * current_price) - remaining_cost;
            summaries.push(PnlAssetSummary {
                symbol,
                total_in,
                total_out,
                avg_buy_price,
                current_price,
                realized_pnl,
                unrealized_pnl,
            });
        }
        summaries.sort_by(|left, right| left.symbol.cmp(&right.symbol));
        Ok(summaries)
    })
    .await
    .map_err(|err| err.to_string())?
}

#[tauri::command]
pub(crate) fn generate_slip39_shares(
    threshold: u8,
    total_shares: u8,
    session_token: String,
    session: tauri::State<'_, SessionState>,
    app_handle: tauri::AppHandle,
) -> Result<Vec<String>, String> {
    if threshold < 2 || total_shares < 2 {
        return Err("SLIP-39 export requires at least 2 shares and a threshold of 2".to_owned());
    }
    if threshold > total_shares {
        return Err("SLIP-39 threshold cannot exceed total shares".to_owned());
    }
    let password = session.password_for_token(&session_token)?;
    require_native_confirmation(
        app_handle,
        "Confirm recovery share export",
        format!(
            "Export {} seed-equivalent SLIP-39 recovery shares with threshold {}.\n\nAnyone with enough shares can recover this wallet.",
            total_shares, threshold
        ),
        "Export",
        "recovery share export cancelled",
    )?;
    vaulted_core::vaulted_generate_slip39_shares(password, threshold, total_shares)
        .map_err(|err| err.to_string())
}

#[tauri::command]
pub(crate) fn restore_from_slip39(
    shares: Vec<String>,
    passphrase: String,
    password: ZeroizingPassword,
    wallet_name: Option<String>,
    app_handle: tauri::AppHandle,
) -> Result<WalletInfo, String> {
    let wallet_name = wallet_name.unwrap_or_else(|| "Main Wallet".to_owned());
    require_native_confirmation(
        app_handle,
        "Confirm SLIP-39 restore",
        format!(
            "Restore SLIP-39 recovery shares into an encrypted wallet named:\n{}",
            wallet_name
        ),
        "Restore",
        "SLIP-39 restore cancelled",
    )?;
    let seed = vaulted_core::vaulted_combine_slip39_shares(&shares, &passphrase)
        .map_err(|err| err.to_string())?;
    vaulted_core::vaulted_restore_wallet_from_seed(
        seed,
        password.into_inner(),
        &wallet_name,
        !passphrase.is_empty(),
    )
    .map(map_wallet_info)
    .map_err(|err| err.to_string())
}

#[tauri::command]
pub(crate) fn get_ledger_status() -> Result<serde_json::Value, String> {
    Err("Ledger support was skipped: policy allows HID, but APDU signing requires a dedicated audited implementation.".to_owned())
}

#[tauri::command]
pub(crate) fn sign_with_ledger(_tx_hex: String, _asset: String) -> Result<String, String> {
    Err("Ledger support was skipped: policy allows HID, but APDU signing requires a dedicated audited implementation.".to_owned())
}

#[tauri::command]
pub(crate) fn export_transactions_csv(password: ZeroizingPassword) -> Result<String, String> {
    vaulted_core::storage::load_tx_history(password.into_inner())
        .map(|history| vaulted_core::storage::transactions_to_csv(&history.transactions))
        .map_err(|err| err.to_string())
}

#[tauri::command]
pub(crate) fn set_tx_label(
    txid: String,
    label: String,
    password: ZeroizingPassword,
) -> Result<(), String> {
    vaulted_core::storage::set_tx_label(&txid, Some(label), password.into_inner())
        .map_err(|err| err.to_string())
}

#[tauri::command]
pub(crate) fn get_address_book(
    password: ZeroizingPassword,
) -> Result<Vec<AddressBookEntry>, String> {
    vaulted_core::storage::load_address_book(password.into_inner())
        .map(|book| {
            book.entries
                .into_iter()
                .map(|entry| AddressBookEntry {
                    label: entry.label,
                    address: entry.address,
                    symbol: entry.symbol,
                })
                .collect()
        })
        .map_err(|err| err.to_string())
}

#[tauri::command]
pub(crate) fn add_address_book_entry(
    entry: AddressBookEntry,
    password: ZeroizingPassword,
) -> Result<(), String> {
    let zpass = password.into_inner();
    let mut book =
        vaulted_core::storage::load_address_book(crate::clone_zeroizing_password(&zpass))
            .unwrap_or_default();
    book.entries
        .retain(|existing| existing.address != entry.address);
    book.entries.push(vaulted_core::storage::AddressBookEntry {
        label: entry.label,
        address: entry.address,
        symbol: entry.symbol,
    });
    vaulted_core::storage::save_address_book(&book, zpass).map_err(|err| err.to_string())
}

#[tauri::command]
pub(crate) fn delete_address_book_entry(
    address: String,
    password: ZeroizingPassword,
) -> Result<(), String> {
    let zpass = password.into_inner();
    let mut book =
        vaulted_core::storage::load_address_book(crate::clone_zeroizing_password(&zpass))
            .unwrap_or_default();
    book.entries.retain(|entry| entry.address != address);
    vaulted_core::storage::save_address_book(&book, zpass).map_err(|err| err.to_string())
}

#[tauri::command]
pub(crate) fn validate_eth_address(address: String) -> Result<(), String> {
    vaulted_core::vaulted_validate_eth_address(&address).map_err(|err| err.to_string())
}

#[tauri::command]
pub(crate) fn add_transaction(tx: Transaction, password: ZeroizingPassword) -> Result<(), String> {
    persist_transaction(tx, password.into_inner())
}

#[tauri::command]
pub(crate) fn set_screen_protection(
    protected: bool,
    session_token: Option<String>,
    session: tauri::State<'_, SessionState>,
    window: tauri::Window,
) -> Result<(), String> {
    if !protected {
        let token = session_token.ok_or_else(|| "session token required".to_owned())?;
        let _password = session.password_for_token(&token)?;
    }
    window
        .set_content_protected(protected)
        .map_err(|err| err.to_string())
}

#[tauri::command]
pub(crate) fn lock_wallet(
    window: tauri::WebviewWindow,
    session: tauri::State<'_, SessionState>,
) -> Result<(), String> {
    session.clear();
    window
        .emit("wallet-lock", ())
        .map_err(|err| err.to_string())
}

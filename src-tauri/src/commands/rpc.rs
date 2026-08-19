use std::collections::{HashMap, HashSet};
use std::str::FromStr;

use base64::Engine;
use sha2::Sha256;
use sha3::{Digest, Keccak256};
use solana_program::pubkey::Pubkey;
use zeroize::Zeroizing;

use crate::{
    clone_zeroizing_password, erc20_decimal_to_smallest, ltc_decimal_to_satoshi,
    persist_transaction, sol_decimal_to_lamports, unix_timestamp, BtcFeeTiers, EthFeeTier,
    EthFeeTiers, EthTxParams, SendLimits, SessionState, SolPriorityFeeTiers, Transaction, Utxo,
    UtxoRef, ZeroizingPassword, SOLANA_SIGNATURE_FEE_LAMPORTS,
};

const DEFAULT_SOL_COMPUTE_UNIT_LIMIT: u32 = 200_000;
const DEFAULT_SPL_COMPUTE_UNIT_LIMIT: u32 = 200_000;
const ENS_REGISTRY: &str = "0x00000000000C2E074eC69A0dFb2997BA6C7d2e1e";
const SNS_NAME_PROGRAM_ID: &str = "namesLPneVptA9Z5rqUDD9tMTWEJwofgaYwp8cawRkX";
const SNS_ROOT_DOMAIN: &str = "58PwtjSDuFHuUkYjH9BYnnQKHfwo9reZhC2zMJv9JPkx";
type BalanceTask = std::pin::Pin<Box<dyn std::future::Future<Output = (String, f64)> + Send>>;

fn base64_decode(value: &str) -> Result<Vec<u8>, String> {
    base64::engine::general_purpose::STANDARD
        .decode(value)
        .map_err(|err| err.to_string())
}

fn default_app_settings() -> crate::AppSettings {
    crate::map_app_settings(vaulted_core::storage::AppSettings::default())
}

fn app_settings_from_password(password: &Zeroizing<String>) -> crate::AppSettings {
    vaulted_core::storage::load_app_settings(clone_zeroizing_password(password))
        .map(crate::map_app_settings)
        .unwrap_or_else(|_| default_app_settings())
}

fn app_settings_from_optional_password(password: Option<ZeroizingPassword>) -> crate::AppSettings {
    password
        .map(ZeroizingPassword::into_inner)
        .as_ref()
        .map(app_settings_from_password)
        .unwrap_or_else(default_app_settings)
}

fn app_settings_and_password(
    password: Option<ZeroizingPassword>,
) -> (crate::AppSettings, Option<Zeroizing<String>>) {
    let password = password.map(ZeroizingPassword::into_inner);
    let settings = password
        .as_ref()
        .map(app_settings_from_password)
        .unwrap_or_else(default_app_settings);
    (settings, password)
}

fn password_from_session(
    session_token: &str,
    session: &tauri::State<'_, SessionState>,
) -> Result<Zeroizing<String>, String> {
    session.password_for_token(session_token)
}

async fn confirm_native_send(
    app_handle: tauri::AppHandle,
    asset: &str,
    amount: &str,
    recipient: &str,
    fee_details: Option<String>,
) -> Result<(), String> {
    use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

    let title = format!("Confirm {asset} transfer");
    let mut message = format!("Send {amount} {asset} to:\n{recipient}");
    if let Some(details) = fee_details.filter(|value| !value.trim().is_empty()) {
        message.push_str("\n\nFee settings:\n");
        message.push_str(&details);
    }
    let confirmed = tauri::async_runtime::spawn_blocking(move || {
        app_handle
            .dialog()
            .message(message)
            .title(title)
            .kind(MessageDialogKind::Warning)
            .buttons(MessageDialogButtons::OkCancelCustom(
                "Send".to_owned(),
                "Cancel".to_owned(),
            ))
            .blocking_show()
    })
    .await
    .map_err(|err| err.to_string())?;

    if confirmed {
        Ok(())
    } else {
        Err("transaction cancelled".to_owned())
    }
}

fn format_wei_as_gwei(value: u128) -> String {
    let whole = value / 1_000_000_000;
    let fractional = value % 1_000_000_000;
    let decimal = if fractional == 0 {
        whole.to_string()
    } else {
        format!("{whole}.{fractional:09}")
            .trim_end_matches('0')
            .to_owned()
    };
    format!("{decimal} gwei ({value} wei)")
}

fn optional_wei_fee_label(value: &Option<String>) -> String {
    value
        .as_deref()
        .and_then(|raw| raw.trim().parse::<u128>().ok())
        .filter(|parsed| *parsed > 0)
        .map(format_wei_as_gwei)
        .unwrap_or_else(|| "auto from RPC estimate".to_owned())
}

fn eth_fee_confirmation_details(
    max_priority_fee_per_gas: &Option<String>,
    max_fee_per_gas: &Option<String>,
) -> String {
    format!(
        "Max priority fee: {}\nMax fee: {}",
        optional_wei_fee_label(max_priority_fee_per_gas),
        optional_wei_fee_label(max_fee_per_gas)
    )
}

fn tracked_btc_addresses(password: &Zeroizing<String>, fallback: String) -> Vec<String> {
    vaulted_core::vaulted_tracked_btc_addresses(clone_zeroizing_password(password))
        .unwrap_or_else(|_| vec![fallback])
}

fn tracked_ltc_addresses(password: &Zeroizing<String>, fallback: String) -> Vec<String> {
    vaulted_core::vaulted_tracked_ltc_addresses(clone_zeroizing_password(password))
        .unwrap_or_else(|_| vec![fallback])
}

fn unique_addresses(addresses: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    addresses
        .into_iter()
        .filter(|address| !address.is_empty())
        .filter(|address| seen.insert(address.clone()))
        .collect()
}

fn rpc_url(chain: &str, settings: &crate::AppSettings) -> String {
    crate::net::get_rpc_url(chain, settings)
}

fn ens_namehash(name: &str) -> [u8; 32] {
    let mut node = [0u8; 32];
    for label in name.trim_end_matches('.').split('.').rev() {
        let label_hash = Keccak256::digest(label.as_bytes());
        let mut hasher = Keccak256::new();
        hasher.update(node);
        hasher.update(label_hash);
        node.copy_from_slice(&hasher.finalize());
    }
    node
}

fn eth_call_payload(selector: &str, node: &[u8; 32]) -> String {
    format!("0x{selector}{}", hex::encode(node))
}

#[tauri::command]
pub(crate) async fn resolve_ens(
    name: String,
    password: Option<ZeroizingPassword>,
) -> Result<String, String> {
    let normalized = name.trim().to_ascii_lowercase();
    if !normalized.ends_with(".eth") {
        return Err("ENS name must end with .eth".to_owned());
    }
    let settings = app_settings_from_optional_password(password);
    let client = crate::net::http_client();
    let eth_rpc_url = rpc_url("ETH", &settings);
    let node = ens_namehash(&normalized);
    let resolver_response: serde_json::Value = client
        .post(&eth_rpc_url)
        .header("Accept", "application/json")
        .json(&serde_json::json!({
            "jsonrpc": "2.0",
            "method": "eth_call",
            "params": [{ "to": ENS_REGISTRY, "data": eth_call_payload("0178b8bf", &node) }, "latest"],
            "id": 1,
        }))
        .send()
        .await
        .map_err(|err| err.to_string())?
        .json()
        .await
        .map_err(|err| err.to_string())?;
    if let Some(error) = resolver_response.get("error") {
        return Err(error.to_string());
    }
    let resolver_hex = resolver_response["result"]
        .as_str()
        .ok_or_else(|| "ENS resolver not found".to_owned())?
        .trim_start_matches("0x");
    if resolver_hex.len() < 40 {
        return Err("ENS resolver not found".to_owned());
    }
    let resolver = format!("0x{}", &resolver_hex[resolver_hex.len() - 40..]);
    if resolver.eq_ignore_ascii_case("0x0000000000000000000000000000000000000000") {
        return Err("ENS resolver not found".to_owned());
    }
    let addr_response: serde_json::Value = client
        .post(eth_rpc_url)
        .header("Accept", "application/json")
        .json(&serde_json::json!({
            "jsonrpc": "2.0",
            "method": "eth_call",
            "params": [{ "to": resolver, "data": eth_call_payload("3b3b57de", &node) }, "latest"],
            "id": 1,
        }))
        .send()
        .await
        .map_err(|err| err.to_string())?
        .json()
        .await
        .map_err(|err| err.to_string())?;
    if let Some(error) = addr_response.get("error") {
        return Err(error.to_string());
    }
    let result = addr_response["result"]
        .as_str()
        .ok_or_else(|| "ENS address not found".to_owned())?
        .trim_start_matches("0x");
    if result.len() < 40 {
        return Err("ENS address not found".to_owned());
    }
    let address = format!("0x{}", &result[result.len() - 40..]);
    if address.eq_ignore_ascii_case("0x0000000000000000000000000000000000000000") {
        return Err("ENS address not found".to_owned());
    }
    Ok(address)
}

fn sns_name_account(name: &str) -> Result<Pubkey, String> {
    let program_id = Pubkey::from_str(SNS_NAME_PROGRAM_ID).map_err(|err| err.to_string())?;
    let root = Pubkey::from_str(SNS_ROOT_DOMAIN).map_err(|err| err.to_string())?;
    let hashed_name =
        Sha256::digest(format!("SPL Name Service{}", name.trim_end_matches(".sol")).as_bytes());
    let seeds: [&[u8]; 3] = [hashed_name.as_ref(), &[0u8; 32], root.as_ref()];
    Ok(Pubkey::find_program_address(&seeds, &program_id).0)
}

#[tauri::command]
pub(crate) async fn resolve_sns(
    name: String,
    password: Option<ZeroizingPassword>,
) -> Result<String, String> {
    let normalized = name.trim().to_ascii_lowercase();
    if !normalized.ends_with(".sol") {
        return Err("SNS name must end with .sol".to_owned());
    }
    let settings = app_settings_from_optional_password(password);
    let account = sns_name_account(&normalized)?;
    let response: serde_json::Value = crate::net::http_client()
        .post(rpc_url("SOL", &settings))
        .header("Accept", "application/json")
        .json(&serde_json::json!({
            "jsonrpc": "2.0",
            "method": "getAccountInfo",
            "params": [account.to_string(), { "encoding": "base64" }],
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
    let data = response["result"]["value"]["data"][0]
        .as_str()
        .ok_or_else(|| "SNS record not found".to_owned())?;
    let bytes = base64_decode(data)?;
    if bytes.len() < 64 {
        return Err("SNS record is missing owner data".to_owned());
    }
    Ok(Pubkey::new_from_array(
        bytes[32..64]
            .try_into()
            .map_err(|_| "SNS owner parse failed".to_owned())?,
    )
    .to_string())
}

pub(crate) async fn fetch_btc_balance(
    address: &str,
    client: &reqwest::Client,
    settings: &crate::AppSettings,
) -> f64 {
    let base_url = rpc_url("BTC", settings);
    let url = format!("{base_url}/address/{address}");
    match client
        .get(&url)
        .header("Accept", "application/json")
        .send()
        .await
    {
        Ok(resp) => match resp.json::<serde_json::Value>().await {
            Ok(data) => {
                let funded = data["chain_stats"]["funded_txo_sum"].as_u64().unwrap_or(0);
                let spent = data["chain_stats"]["spent_txo_sum"].as_u64().unwrap_or(0);
                funded.saturating_sub(spent) as f64 / 100_000_000.0
            }
            Err(_) => 0.0,
        },
        Err(_) => 0.0,
    }
}

async fn fetch_btc_balance_for_addresses(
    addresses: Vec<String>,
    client: &reqwest::Client,
    settings: &crate::AppSettings,
) -> f64 {
    let mut total = 0.0;
    for address in unique_addresses(addresses) {
        total += fetch_btc_balance(&address, client, settings).await;
    }
    total
}

pub(crate) async fn fetch_eth_balance(address: &str, client: &reqwest::Client) -> f64 {
    let url = format!(
        "https://api.etherscan.io/api?module=account&action=balance&address={address}&tag=latest"
    );
    match client
        .get(&url)
        .header("Accept", "application/json")
        .send()
        .await
    {
        Ok(resp) => match resp.json::<serde_json::Value>().await {
            Ok(data) => data["result"]
                .as_str()
                .and_then(|value| value.parse::<f64>().ok())
                .map(|wei| wei / 1_000_000_000_000_000_000.0)
                .unwrap_or(0.0),
            Err(_) => 0.0,
        },
        Err(_) => 0.0,
    }
}

pub(crate) async fn fetch_sol_balance(
    address: &str,
    client: &reqwest::Client,
    settings: &crate::AppSettings,
) -> f64 {
    let sol_rpc_url = rpc_url("SOL", settings);
    match client
        .post(sol_rpc_url)
        .header("Accept", "application/json")
        .json(&serde_json::json!({
          "jsonrpc": "2.0",
          "id": 1,
          "method": "getBalance",
          "params": [address],
        }))
        .send()
        .await
    {
        Ok(resp) => match resp.json::<serde_json::Value>().await {
            Ok(data) => data["result"]["value"].as_f64().unwrap_or(0.0) / 1_000_000_000.0,
            Err(_) => 0.0,
        },
        Err(_) => 0.0,
    }
}

pub(crate) async fn fetch_sol_balance_lamports(
    address: &str,
    client: &reqwest::Client,
    settings: &crate::AppSettings,
) -> Result<u64, String> {
    let sol_rpc_url = rpc_url("SOL", settings);
    let response: serde_json::Value = client
        .post(sol_rpc_url)
        .header("Accept", "application/json")
        .json(&serde_json::json!({
          "jsonrpc": "2.0",
          "id": 1,
          "method": "getBalance",
          "params": [address],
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

    response["result"]["value"]
        .as_u64()
        .ok_or_else(|| "missing solana balance".to_owned())
}

pub(crate) async fn fetch_sol_rent_exempt_minimum(
    client: &reqwest::Client,
    settings: &crate::AppSettings,
) -> Result<u64, String> {
    let sol_rpc_url = rpc_url("SOL", settings);
    let response: serde_json::Value = client
        .post(sol_rpc_url)
        .header("Accept", "application/json")
        .json(&serde_json::json!({
          "jsonrpc": "2.0",
          "id": 1,
          "method": "getMinimumBalanceForRentExemption",
          "params": [0],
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
        .as_u64()
        .ok_or_else(|| "missing rent exemption amount".to_owned())
}

pub(crate) async fn fetch_eth_balance_wei(
    address: &str,
    client: &reqwest::Client,
    settings: &crate::AppSettings,
) -> Result<u128, String> {
    let eth_rpc_url = rpc_url("ETH", settings);
    let response: serde_json::Value = client
        .post(eth_rpc_url)
        .header("Accept", "application/json")
        .json(&serde_json::json!({
          "jsonrpc": "2.0",
          "method": "eth_getBalance",
          "params": [address, "latest"],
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

    let balance_hex = response["result"]
        .as_str()
        .ok_or_else(|| "missing eth balance".to_owned())?;
    u128::from_str_radix(balance_hex.trim_start_matches("0x"), 16)
        .map_err(|_| "invalid eth balance".to_owned())
}

pub(crate) async fn fetch_erc20_balance_smallest(
    address: &str,
    contract: &str,
    client: &reqwest::Client,
) -> Result<u128, String> {
    let url = format!(
        "https://api.etherscan.io/api?module=account&action=tokenbalance&contractaddress={contract}&address={address}&tag=latest"
    );
    let response: serde_json::Value = client
        .get(&url)
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|err| err.to_string())?
        .json()
        .await
        .map_err(|err| err.to_string())?;

    response["result"]
        .as_str()
        .ok_or_else(|| "missing token balance".to_owned())?
        .parse::<u128>()
        .map_err(|_| "invalid token balance".to_owned())
}

pub(crate) async fn fetch_ltc_balance(
    address: &str,
    client: &reqwest::Client,
    settings: &crate::AppSettings,
) -> f64 {
    let base_url = rpc_url("LTC", settings);
    let url = format!("{base_url}/addrs/{address}/balance");
    match client
        .get(&url)
        .header("Accept", "application/json")
        .send()
        .await
    {
        Ok(resp) => match resp.json::<serde_json::Value>().await {
            Ok(data) => data["balance"].as_f64().unwrap_or(0.0) / 100_000_000.0,
            Err(_) => 0.0,
        },
        Err(_) => 0.0,
    }
}

async fn fetch_ltc_balance_for_addresses(
    addresses: Vec<String>,
    client: &reqwest::Client,
    settings: &crate::AppSettings,
) -> f64 {
    let mut total = 0.0;
    for address in unique_addresses(addresses) {
        total += fetch_ltc_balance(&address, client, settings).await;
    }
    total
}

pub(crate) async fn fetch_erc20_balance(
    address: &str,
    contract: &str,
    _symbol: &str,
    client: &reqwest::Client,
) -> f64 {
    let url = format!(
    "https://api.etherscan.io/api?module=account&action=tokenbalance&contractaddress={contract}&address={address}&tag=latest"
  );
    match client
        .get(&url)
        .header("Accept", "application/json")
        .send()
        .await
    {
        Ok(resp) => match resp.json::<serde_json::Value>().await {
            Ok(data) => data["result"]
                .as_str()
                .and_then(|value| value.parse::<f64>().ok())
                .map(|raw| raw / 1_000_000.0)
                .unwrap_or(0.0),
            Err(_) => 0.0,
        },
        Err(_) => 0.0,
    }
}

fn compact_address(value: &str) -> String {
    if value.len() <= 14 {
        value.to_owned()
    } else {
        format!("{}...{}", &value[..6], &value[value.len() - 4..])
    }
}

fn erc20_contract_for_symbol(symbol: &str) -> Option<&'static str> {
    match symbol.to_uppercase().as_str() {
        "USDT" => Some("0xdAC17F958D2ee523a2206206994597C13D831ec7"),
        "USDC" => Some("0xA0b86991c6218b36c1d19D4a2e9Eb0cE3606eB48"),
        _ => None,
    }
}

fn confirmation_status(confirmations: u64, required: u64) -> String {
    if confirmations >= required {
        "confirmed".to_owned()
    } else {
        "pending".to_owned()
    }
}

fn trim_trailing_zeroes_decimal(value: String) -> String {
    if let Some((number, suffix)) = value.split_once(' ') {
        let trimmed = trim_trailing_zeroes_decimal(number.to_owned());
        return format!("{trimmed} {suffix}");
    }

    if let Some((whole, fractional)) = value.split_once('.') {
        let trimmed_fractional = fractional.trim_end_matches('0');
        if trimmed_fractional.is_empty() {
            whole.to_owned()
        } else {
            format!("{whole}.{trimmed_fractional}")
        }
    } else {
        value
    }
}

fn format_sol_broadcast_error(
    error: &serde_json::Value,
    balance_lamports: u64,
    rent_exempt_minimum_lamports: u64,
) -> String {
    let serialized = error.to_string();
    if serialized.contains("Rent") || serialized.contains("insufficient funds for rent") {
        return format!(
            "Transaction rejected by Solana. Leave at least {:.9} SOL in the wallet for rent, or send at most {:.9} SOL after the network fee.",
            rent_exempt_minimum_lamports as f64 / 1_000_000_000.0,
            balance_lamports.saturating_sub(SOLANA_SIGNATURE_FEE_LAMPORTS) as f64 / 1_000_000_000.0
        );
    }

    error
        .get("message")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
        .unwrap_or(serialized)
}

#[tauri::command]
pub(crate) async fn fetch_recent_transactions(
    symbol: String,
    address: String,
    last_seen_txid: Option<String>,
    password: ZeroizingPassword,
) -> Result<Vec<Transaction>, String> {
    let password = password.into_inner();
    let settings = app_settings_from_password(&password);
    let client = crate::net::http_client();
    let known_txids: std::collections::HashSet<String> =
        vaulted_core::storage::load_tx_history(clone_zeroizing_password(&password))
            .map(|history| {
                history
                    .transactions
                    .into_iter()
                    .map(|tx| tx.tx_id)
                    .collect()
            })
            .unwrap_or_default();
    let is_known = |txid: &str| -> bool {
        last_seen_txid.as_deref() == Some(txid) || known_txids.contains(txid)
    };
    let symbol_upper = symbol.to_uppercase();
    let address_lower = address.to_lowercase();
    let mut transactions = Vec::new();

    match symbol_upper.as_str() {
        "BTC" => {
            let btc_rpc_url = rpc_url("BTC", &settings);
            let tracked = unique_addresses(tracked_btc_addresses(&password, address.clone()));
            let tracked_set = tracked.iter().cloned().collect::<HashSet<_>>();
            let mut seen = HashSet::new();
            for tracked_address in tracked {
                let txs = client
                    .get(format!("{btc_rpc_url}/address/{tracked_address}/txs"))
                    .header("Accept", "application/json")
                    .send()
                    .await
                    .map_err(|err| err.to_string())?
                    .json::<Vec<serde_json::Value>>()
                    .await
                    .map_err(|err| err.to_string())?;

                for tx in txs {
                    let txid = tx["txid"].as_str().unwrap_or_default().to_owned();
                    if txid.is_empty() || is_known(&txid) {
                        break;
                    }
                    if !seen.insert(txid.clone()) {
                        continue;
                    }
                    let received_sat = tx["vout"]
                        .as_array()
                        .map(|outputs| {
                            outputs
                                .iter()
                                .filter(|output| {
                                    output["scriptpubkey_address"]
                                        .as_str()
                                        .map(|address| tracked_set.contains(address))
                                        .unwrap_or(false)
                                })
                                .map(|output| output["value"].as_u64().unwrap_or(0))
                                .sum::<u64>()
                        })
                        .unwrap_or(0);
                    let sent_sat = tx["vin"]
                        .as_array()
                        .map(|inputs| {
                            inputs
                                .iter()
                                .filter(|input| {
                                    input["prevout"]["scriptpubkey_address"]
                                        .as_str()
                                        .map(|address| tracked_set.contains(address))
                                        .unwrap_or(false)
                                })
                                .map(|input| input["prevout"]["value"].as_u64().unwrap_or(0))
                                .sum::<u64>()
                        })
                        .unwrap_or(0);
                    let (tx_type, amount_sat) = if received_sat >= sent_sat {
                        ("received", received_sat.saturating_sub(sent_sat))
                    } else {
                        ("sent", sent_sat.saturating_sub(received_sat))
                    };
                    if amount_sat == 0 {
                        continue;
                    }
                    transactions.push(Transaction {
                        tx_type: tx_type.to_owned(),
                        symbol: "BTC".to_owned(),
                        amount: format!("{:.8}", amount_sat as f64 / 100_000_000.0),
                        address: compact_address(&tracked_address),
                        timestamp: tx["status"]["block_time"]
                            .as_u64()
                            .unwrap_or_else(unix_timestamp),
                        tx_id: txid,
                        fee: if tx_type == "sent" {
                            format!(
                                "{:.8}",
                                tx["fee"].as_u64().unwrap_or(0) as f64 / 100_000_000.0
                            )
                        } else {
                            "0".to_owned()
                        },
                        status: if tx["status"]["confirmed"].as_bool().unwrap_or(false) {
                            "confirmed".to_owned()
                        } else {
                            "pending".to_owned()
                        },
                        network: "Bitcoin".to_owned(),
                        label: None,
                        fiat_value_at_time: None,
                        cost_basis_fiat: None,
                    });
                }
            }
        }
        "ETH" => {
            let data = client
        .get(format!("https://api.etherscan.io/api?module=account&action=txlist&address={address}&sort=desc&page=1&offset=10"))
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|err| err.to_string())?
        .json::<serde_json::Value>()
        .await
        .map_err(|err| err.to_string())?;

            for tx in data["result"].as_array().cloned().unwrap_or_default() {
                let txid = tx["hash"].as_str().unwrap_or_default().to_owned();
                if txid.is_empty() || is_known(&txid) {
                    break;
                }
                let from = tx["from"].as_str().unwrap_or_default().to_lowercase();
                let to = tx["to"].as_str().unwrap_or_default().to_lowercase();
                let tx_type = if to == address_lower {
                    "received"
                } else if from == address_lower {
                    "sent"
                } else {
                    continue;
                };
                let value_wei = tx["value"]
                    .as_str()
                    .unwrap_or("0")
                    .parse::<f64>()
                    .unwrap_or(0.0);
                let confirmations = tx["confirmations"]
                    .as_str()
                    .and_then(|value| value.parse::<u64>().ok())
                    .unwrap_or(0);
                let gas_price = tx["gasPrice"]
                    .as_str()
                    .and_then(|value| value.parse::<u128>().ok())
                    .unwrap_or(0);
                let gas_used = tx["gasUsed"]
                    .as_str()
                    .and_then(|value| value.parse::<u128>().ok())
                    .unwrap_or(0);
                let fee_wei = gas_price.saturating_mul(gas_used);
                transactions.push(Transaction {
                    tx_type: tx_type.to_owned(),
                    symbol: symbol_upper.clone(),
                    amount: format!("{:.8}", value_wei / 1_000_000_000_000_000_000.0),
                    address: compact_address(if tx_type == "received" { &from } else { &to }),
                    timestamp: tx["timeStamp"]
                        .as_str()
                        .and_then(|v| v.parse::<u64>().ok())
                        .unwrap_or_else(unix_timestamp),
                    tx_id: txid,
                    fee: if tx_type == "sent" {
                        trim_trailing_zeroes_decimal(format!(
                            "{:.18}",
                            fee_wei as f64 / 1_000_000_000_000_000_000.0
                        ))
                    } else {
                        "0".to_owned()
                    },
                    status: if tx["txreceipt_status"].as_str() == Some("1") {
                        confirmation_status(confirmations, 5)
                    } else {
                        "pending".to_owned()
                    },
                    network: "Ethereum".to_owned(),
                    label: None,
                    fiat_value_at_time: None,
                    cost_basis_fiat: None,
                });
            }
        }
        "USDT" | "USDC" => {
            let contract = erc20_contract_for_symbol(&symbol_upper)
                .ok_or_else(|| format!("unsupported token history symbol: {symbol_upper}"))?;
            let data = client
        .get(format!(
          "https://api.etherscan.io/api?module=account&action=tokentx&contractaddress={contract}&address={address}&sort=desc&page=1&offset=10"
        ))
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|err| err.to_string())?
        .json::<serde_json::Value>()
        .await
        .map_err(|err| err.to_string())?;

            for tx in data["result"].as_array().cloned().unwrap_or_default() {
                let txid = tx["hash"].as_str().unwrap_or_default().to_owned();
                if txid.is_empty() || is_known(&txid) {
                    break;
                }
                let from = tx["from"].as_str().unwrap_or_default().to_lowercase();
                let to = tx["to"].as_str().unwrap_or_default().to_lowercase();
                let tx_type = if to == address_lower {
                    "received"
                } else if from == address_lower {
                    "sent"
                } else {
                    continue;
                };
                let decimals = tx["tokenDecimal"]
                    .as_str()
                    .and_then(|value| value.parse::<u32>().ok())
                    .unwrap_or(6);
                let raw_value = tx["value"].as_str().unwrap_or("0");
                let amount = raw_value.parse::<f64>().unwrap_or(0.0) / 10f64.powi(decimals as i32);
                let confirmations = tx["confirmations"]
                    .as_str()
                    .and_then(|value| value.parse::<u64>().ok())
                    .unwrap_or(0);
                let gas_price = tx["gasPrice"]
                    .as_str()
                    .and_then(|value| value.parse::<u128>().ok())
                    .unwrap_or(0);
                let gas_used = tx["gasUsed"]
                    .as_str()
                    .and_then(|value| value.parse::<u128>().ok())
                    .unwrap_or(0);
                let fee_wei = gas_price.saturating_mul(gas_used);
                transactions.push(Transaction {
                    tx_type: tx_type.to_owned(),
                    symbol: symbol_upper.clone(),
                    amount: format!("{amount:.6}"),
                    address: compact_address(if tx_type == "received" { &from } else { &to }),
                    timestamp: tx["timeStamp"]
                        .as_str()
                        .and_then(|v| v.parse::<u64>().ok())
                        .unwrap_or_else(unix_timestamp),
                    tx_id: txid,
                    fee: if tx_type == "sent" {
                        trim_trailing_zeroes_decimal(format!(
                            "{:.18} ETH",
                            fee_wei as f64 / 1_000_000_000_000_000_000.0
                        ))
                    } else {
                        "0 ETH".to_owned()
                    },
                    status: if tx["txreceipt_status"].as_str() == Some("1") {
                        confirmation_status(confirmations, 5)
                    } else {
                        "pending".to_owned()
                    },
                    network: "Ethereum".to_owned(),
                    label: None,
                    fiat_value_at_time: None,
                    cost_basis_fiat: None,
                });
            }
        }
        "SOL" => {
            let sol_rpc_url = rpc_url("SOL", &settings);
            let data = client
                .post(&sol_rpc_url)
                .header("Accept", "application/json")
                .json(&serde_json::json!({
                  "jsonrpc": "2.0",
                  "id": 1,
                  "method": "getSignaturesForAddress",
                  "params": [address, { "limit": 10 }],
                }))
                .send()
                .await
                .map_err(|err| err.to_string())?
                .json::<serde_json::Value>()
                .await
                .map_err(|err| err.to_string())?;

            let mut pending_entries: Vec<(String, serde_json::Value)> = Vec::new();
            for tx in data["result"].as_array().cloned().unwrap_or_default() {
                let txid = tx["signature"].as_str().unwrap_or_default().to_owned();
                if txid.is_empty() || is_known(&txid) {
                    break;
                }
                pending_entries.push((txid, tx));
            }

            let detail_futures = pending_entries.iter().map(|(txid, _)| {
                let client = client.clone();
                let txid = txid.clone();
                let sol_rpc_url = sol_rpc_url.clone();
                async move {
                    client
                        .post(sol_rpc_url)
                        .header("Accept", "application/json")
                        .json(&serde_json::json!({
                          "jsonrpc": "2.0",
                          "id": 1,
                          "method": "getTransaction",
                          "params": [
                            txid,
                            {
                              "encoding": "jsonParsed",
                              "maxSupportedTransactionVersion": 0
                            }
                          ],
                        }))
                        .send()
                        .await
                        .map_err(|err| err.to_string())?
                        .json::<serde_json::Value>()
                        .await
                        .map_err(|err| err.to_string())
                }
            });
            let details = futures::future::join_all(detail_futures).await;

            for ((txid, tx), detail_result) in pending_entries.into_iter().zip(details) {
                let detail = detail_result?;
                let mut received_lamports = 0u64;
                let mut sent_lamports = 0u64;
                if let Some(instructions) =
                    detail["result"]["transaction"]["message"]["instructions"].as_array()
                {
                    for instruction in instructions {
                        if instruction["program"].as_str() != Some("system") {
                            continue;
                        }
                        let parsed = &instruction["parsed"];
                        if parsed["type"].as_str() != Some("transfer") {
                            continue;
                        }
                        let info = &parsed["info"];
                        let lamports = info["lamports"].as_u64().unwrap_or(0);
                        let source = info["source"].as_str().unwrap_or_default();
                        let destination = info["destination"].as_str().unwrap_or_default();
                        if destination == address {
                            received_lamports = received_lamports.saturating_add(lamports);
                        }
                        if source == address {
                            sent_lamports = sent_lamports.saturating_add(lamports);
                        }
                    }
                }
                let (tx_type, lamports) = if received_lamports >= sent_lamports {
                    ("received", received_lamports.saturating_sub(sent_lamports))
                } else {
                    ("sent", sent_lamports.saturating_sub(received_lamports))
                };
                if lamports == 0 {
                    continue;
                }
                let fee_lamports = detail["result"]["meta"]["fee"].as_u64().unwrap_or(0);
                transactions.push(Transaction {
                    tx_type: tx_type.to_owned(),
                    symbol: "SOL".to_owned(),
                    amount: format!("{:.9}", lamports as f64 / 1_000_000_000.0),
                    address: compact_address(&address),
                    timestamp: tx["blockTime"].as_u64().unwrap_or_else(unix_timestamp),
                    tx_id: txid,
                    fee: if tx_type == "sent" {
                        trim_trailing_zeroes_decimal(format!(
                            "{:.9}",
                            fee_lamports as f64 / 1_000_000_000.0
                        ))
                    } else {
                        "0".to_owned()
                    },
                    status: if tx["confirmationStatus"].as_str() == Some("finalized") {
                        "confirmed".to_owned()
                    } else {
                        "pending".to_owned()
                    },
                    network: "Solana".to_owned(),
                    label: None,
                    fiat_value_at_time: None,
                    cost_basis_fiat: None,
                });
            }
        }
        "LTC" => {
            let ltc_rpc_url = rpc_url("LTC", &settings);
            let data = client
                .get(format!("{ltc_rpc_url}/addrs/{address}/full?limit=10"))
                .header("Accept", "application/json")
                .send()
                .await
                .map_err(|err| err.to_string())?
                .json::<serde_json::Value>()
                .await
                .map_err(|err| err.to_string())?;

            for tx in data["txs"].as_array().cloned().unwrap_or_default() {
                let txid = tx["hash"].as_str().unwrap_or_default().to_owned();
                if txid.is_empty() || is_known(&txid) {
                    break;
                }
                let received_sat = tx["outputs"]
                    .as_array()
                    .map(|outputs| {
                        outputs
                            .iter()
                            .filter_map(|output| {
                                output["addresses"].as_array().and_then(|addresses| {
                                    addresses
                                        .iter()
                                        .any(|entry| entry.as_str() == Some(address.as_str()))
                                        .then(|| output["value"].as_u64().unwrap_or(0))
                                })
                            })
                            .sum::<u64>()
                    })
                    .unwrap_or(0);
                let sent_sat = tx["inputs"]
                    .as_array()
                    .map(|inputs| {
                        inputs
                            .iter()
                            .filter_map(|input| {
                                input["addresses"].as_array().and_then(|addresses| {
                                    addresses
                                        .iter()
                                        .any(|entry| entry.as_str() == Some(address.as_str()))
                                        .then(|| input["output_value"].as_u64().unwrap_or(0))
                                })
                            })
                            .sum::<u64>()
                    })
                    .unwrap_or(0);
                let (tx_type, amount_sat) = if received_sat >= sent_sat {
                    ("received", received_sat.saturating_sub(sent_sat))
                } else {
                    ("sent", sent_sat.saturating_sub(received_sat))
                };
                if amount_sat == 0 {
                    continue;
                }
                transactions.push(Transaction {
                    tx_type: tx_type.to_owned(),
                    symbol: "LTC".to_owned(),
                    amount: format!("{:.8}", amount_sat as f64 / 100_000_000.0),
                    address: compact_address(&address),
                    timestamp: unix_timestamp(),
                    tx_id: txid,
                    fee: if tx_type == "sent" {
                        trim_trailing_zeroes_decimal(format!(
                            "{:.8}",
                            tx["fees"].as_u64().unwrap_or(0) as f64 / 100_000_000.0
                        ))
                    } else {
                        "0".to_owned()
                    },
                    status: confirmation_status(tx["confirmations"].as_u64().unwrap_or(0), 5),
                    network: "Litecoin".to_owned(),
                    label: None,
                    fiat_value_at_time: None,
                    cost_basis_fiat: None,
                });
            }
        }
        _ => {}
    }

    Ok(transactions)
}

#[tauri::command]
pub(crate) async fn fetch_balances(
    addresses: HashMap<String, String>,
    password: Option<ZeroizingPassword>,
) -> Result<HashMap<String, f64>, String> {
    let client = crate::net::http_client();
    let (settings, password) = app_settings_and_password(password);
    let mut tasks: Vec<BalanceTask> = Vec::new();

    if let Some(address) = addresses
        .get("BTC")
        .filter(|address| !address.is_empty())
        .cloned()
    {
        let addresses = password
            .as_ref()
            .map(|password| tracked_btc_addresses(password, address.clone()))
            .unwrap_or_else(|| vec![address.clone()]);
        let client = client.clone();
        let settings = settings.clone();
        tasks.push(Box::pin(async move {
            (
                "BTC".to_owned(),
                fetch_btc_balance_for_addresses(addresses, &client, &settings).await,
            )
        }));
    }
    if let Some(address) = addresses
        .get("ETH")
        .filter(|address| !address.is_empty())
        .cloned()
    {
        let client = client.clone();
        tasks.push(Box::pin(async move {
            ("ETH".to_owned(), fetch_eth_balance(&address, &client).await)
        }));
    }
    if let Some(address) = addresses
        .get("SOL")
        .filter(|address| !address.is_empty())
        .cloned()
    {
        let client = client.clone();
        let settings = settings.clone();
        tasks.push(Box::pin(async move {
            (
                "SOL".to_owned(),
                fetch_sol_balance(&address, &client, &settings).await,
            )
        }));
    }
    if let Some(address) = addresses
        .get("LTC")
        .filter(|address| !address.is_empty())
        .cloned()
    {
        let addresses = password
            .as_ref()
            .map(|password| tracked_ltc_addresses(password, address.clone()))
            .unwrap_or_else(|| vec![address.clone()]);
        let client = client.clone();
        let settings = settings.clone();
        tasks.push(Box::pin(async move {
            (
                "LTC".to_owned(),
                fetch_ltc_balance_for_addresses(addresses, &client, &settings).await,
            )
        }));
    }
    if let Some(address) = addresses
        .get("ETH")
        .filter(|address| !address.is_empty())
        .cloned()
    {
        for (symbol, contract) in [
            ("USDT", "0xdAC17F958D2ee523a2206206994597C13D831ec7"),
            ("USDC", "0xA0b86991c6218b36c1d19D4a2e9Eb0cE3606eB48"),
        ] {
            let client = client.clone();
            let address = address.clone();
            tasks.push(Box::pin(async move {
                (
                    symbol.to_owned(),
                    fetch_erc20_balance(&address, contract, symbol, &client).await,
                )
            }));
        }
    }

    let results = futures::future::join_all(tasks).await;
    Ok(results.into_iter().collect())
}

#[tauri::command]
pub(crate) async fn get_erc20_balance(
    contract_address: String,
    wallet_address: String,
) -> Result<String, String> {
    let client = crate::net::http_client();
    fetch_erc20_balance_smallest(&wallet_address, &contract_address, &client)
        .await
        .map(|value| value.to_string())
}

#[tauri::command]
pub(crate) async fn get_spl_balance(
    mint_address: String,
    wallet_address: String,
    password: Option<ZeroizingPassword>,
) -> Result<String, String> {
    let client = crate::net::http_client();
    let settings = app_settings_from_optional_password(password);
    let sol_rpc_url = rpc_url("SOL", &settings);
    let response: serde_json::Value = client
        .post(sol_rpc_url)
        .header("Accept", "application/json")
        .json(&serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "getTokenAccountsByOwner",
            "params": [
                wallet_address,
                { "mint": mint_address },
                { "encoding": "jsonParsed" }
            ],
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
    Ok(response["result"]["value"]
        .as_array()
        .and_then(|accounts| accounts.first())
        .and_then(|account| {
            account["account"]["data"]["parsed"]["info"]["tokenAmount"]["amount"].as_str()
        })
        .unwrap_or("0")
        .to_owned())
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn sign_and_send_spl_transfer(
    session_token: String,
    mint_address: String,
    recipient: String,
    amount_smallest: String,
    compute_unit_price_microlamports: Option<u64>,
    fiat_value_at_time: Option<String>,
    session: tauri::State<'_, SessionState>,
    app_handle: tauri::AppHandle,
) -> Result<String, String> {
    let password = password_from_session(&session_token, &session)?;
    confirm_native_send(
        app_handle,
        "SPL",
        &amount_smallest,
        &recipient,
        Some(format!(
            "Priority fee: {} microlamports/CU\nCompute unit limit: {}",
            compute_unit_price_microlamports.unwrap_or_default(),
            DEFAULT_SPL_COMPUTE_UNIT_LIMIT
        )),
    )
    .await?;
    sign_and_send_spl_transfer_with_password(
        password,
        mint_address,
        recipient,
        amount_smallest,
        compute_unit_price_microlamports,
        fiat_value_at_time,
    )
    .await
}

pub(crate) async fn sign_and_send_spl_transfer_with_password(
    password: Zeroizing<String>,
    mint_address: String,
    recipient: String,
    amount_smallest: String,
    compute_unit_price_microlamports: Option<u64>,
    fiat_value_at_time: Option<String>,
) -> Result<String, String> {
    let amount = amount_smallest
        .parse::<u64>()
        .map_err(|err| format!("invalid SPL amount: {err}"))?;
    let settings = app_settings_from_password(&password);
    let password_for_address_lookup = clone_zeroizing_password(&password);
    let password_for_history = clone_zeroizing_password(&password);
    let wallet = tauri::async_runtime::spawn_blocking(move || {
        vaulted_core::vaulted_get_addresses(password_for_address_lookup)
            .map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| err.to_string())??;

    let recipient_ata =
        vaulted_core::vaulted_derive_associated_token_account(&recipient, &mint_address)
            .map_err(|err| err.to_string())?;
    let client = crate::net::http_client();
    let sol_rpc_url = rpc_url("SOL", &settings);
    let account_response: serde_json::Value = client
        .post(&sol_rpc_url)
        .header("Accept", "application/json")
        .json(&serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "getAccountInfo",
            "params": [recipient_ata, { "encoding": "base64" }],
        }))
        .send()
        .await
        .map_err(|err| err.to_string())?
        .json()
        .await
        .map_err(|err| err.to_string())?;
    if let Some(error) = account_response.get("error") {
        return Err(error.to_string());
    }
    let create_recipient_associated_token_account = account_response["result"]["value"].is_null();

    let blockhash_response: serde_json::Value = client
        .post(&sol_rpc_url)
        .header("Accept", "application/json")
        .json(&serde_json::json!({
          "jsonrpc": "2.0",
          "id": 1,
          "method": "getLatestBlockhash",
          "params": [],
        }))
        .send()
        .await
        .map_err(|err| err.to_string())?
        .json()
        .await
        .map_err(|err| err.to_string())?;
    if let Some(error) = blockhash_response.get("error") {
        return Err(error.to_string());
    }
    let recent_blockhash = blockhash_response["result"]["value"]["blockhash"]
        .as_str()
        .ok_or_else(|| "missing recent blockhash".to_owned())?
        .to_owned();

    let compute_unit_price_microlamports = compute_unit_price_microlamports.unwrap_or_default();
    let recipient_for_signing = recipient.clone();
    let mint_for_history = mint_address.clone();
    let signed_tx = tauri::async_runtime::spawn_blocking(move || {
        vaulted_core::vaulted_sign_spl_token_transfer(
            password,
            vaulted_core::SplTransferInput {
                mint_address,
                recipient_owner_address: recipient_for_signing,
                amount,
                recent_blockhash,
                create_recipient_associated_token_account,
                compute_unit_price_microlamports,
                compute_unit_limit: DEFAULT_SPL_COMPUTE_UNIT_LIMIT,
            },
        )
        .map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| err.to_string())??;

    let response: serde_json::Value = client
        .post(&sol_rpc_url)
        .header("Accept", "application/json")
        .json(&serde_json::json!({
          "jsonrpc": "2.0",
          "id": 1,
          "method": "sendTransaction",
          "params": [signed_tx, { "encoding": "base58" }],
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
    let txid = response["result"]
        .as_str()
        .ok_or_else(|| "missing spl transaction signature".to_owned())?
        .to_owned();

    persist_transaction(
        Transaction {
            tx_type: "sent".to_owned(),
            symbol: "SPL".to_owned(),
            amount: amount_smallest,
            address: recipient,
            timestamp: unix_timestamp(),
            tx_id: txid.clone(),
            fee: "pending".to_owned(),
            status: "pending".to_owned(),
            network: format!("Solana token {mint_for_history}"),
            label: None,
            cost_basis_fiat: fiat_value_at_time
                .as_deref()
                .and_then(|value| value.parse::<f64>().ok()),
            fiat_value_at_time,
        },
        password_for_history,
    )?;

    let _ = wallet;
    Ok(txid)
}

#[tauri::command]
pub(crate) async fn get_send_limits(
    password: ZeroizingPassword,
    symbol: String,
    fee_rate_sat_per_vb: Option<u64>,
    eth_max_fee_per_gas: Option<String>,
    sol_compute_unit_price_microlamports: Option<u64>,
) -> Result<SendLimits, String> {
    let password = password.into_inner();
    let settings = app_settings_from_password(&password);
    let password_for_wallet = clone_zeroizing_password(&password);
    let wallet = tauri::async_runtime::spawn_blocking(move || {
        vaulted_core::vaulted_get_addresses(password_for_wallet).map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| err.to_string())??;

    let client = crate::net::http_client();
    match symbol.to_uppercase().as_str() {
        "BTC" => {
            let btc_addresses = tracked_btc_addresses(&password, wallet.btc_address.clone());
            let (utxos_result, fee_result) = futures::join!(
                fetch_btc_utxos_for_addresses(btc_addresses, &settings),
                fetch_btc_fee_with_settings(&settings)
            );
            let utxos = utxos_result?;
            let balance_sat = utxos
                .iter()
                .fold(0u64, |sum, utxo| sum.saturating_add(utxo.value));
            let fee_rate_sat_vb = fee_rate_sat_per_vb.unwrap_or(fee_result?);
            let estimated_vbytes = (utxos.len() as u64 * 148) + (2 * 34) + 10;
            let fee_sat = if utxos.is_empty() {
                0
            } else {
                fee_rate_sat_vb.saturating_mul(estimated_vbytes)
            };
            Ok(SendLimits {
                symbol: "BTC".to_owned(),
                balance_smallest: balance_sat.to_string(),
                max_spendable_smallest: balance_sat.saturating_sub(fee_sat).to_string(),
                fee_smallest: fee_sat.to_string(),
                fee_asset_symbol: "BTC".to_owned(),
                reserve_smallest: "0".to_owned(),
                decimals: 8,
            })
        }
        "LTC" => {
            let ltc_addresses = tracked_ltc_addresses(&password, wallet.ltc_address.clone());
            let utxos = fetch_ltc_utxos_for_addresses(ltc_addresses, &settings).await?;
            let balance_sat = utxos
                .iter()
                .fold(0u64, |sum, utxo| sum.saturating_add(utxo.value));
            let fee_sat = if balance_sat == 0 { 0 } else { 2_000u64 };
            Ok(SendLimits {
                symbol: "LTC".to_owned(),
                balance_smallest: balance_sat.to_string(),
                max_spendable_smallest: balance_sat.saturating_sub(fee_sat).to_string(),
                fee_smallest: fee_sat.to_string(),
                fee_asset_symbol: "LTC".to_owned(),
                reserve_smallest: "0".to_owned(),
                decimals: 8,
            })
        }
        "ETH" => {
            let eth_address = wallet.eth_address.clone();
            let (balance_result, params_result) = futures::join!(
                fetch_eth_balance_wei(&eth_address, &client, &settings),
                fetch_eth_tx_params_with_settings(wallet.eth_address, &settings),
            );
            let balance_wei = balance_result?;
            let tx_params = params_result?;
            let gas_price = eth_max_fee_per_gas
                .as_deref()
                .and_then(|value| value.parse::<u128>().ok())
                .filter(|value| *value > 0)
                .unwrap_or_else(|| u128::from(tx_params.gas_price_wei));
            let fee_wei = gas_price * 21_000u128;
            Ok(SendLimits {
                symbol: "ETH".to_owned(),
                balance_smallest: balance_wei.to_string(),
                max_spendable_smallest: balance_wei.saturating_sub(fee_wei).to_string(),
                fee_smallest: fee_wei.to_string(),
                fee_asset_symbol: "ETH".to_owned(),
                reserve_smallest: "0".to_owned(),
                decimals: 18,
            })
        }
        "SOL" => {
            let (balance_result, rent_result) = futures::join!(
                fetch_sol_balance_lamports(&wallet.sol_address, &client, &settings),
                fetch_sol_rent_exempt_minimum(&client, &settings),
            );
            let balance_lamports = balance_result?;
            let rent_exempt_minimum_lamports = rent_result?;
            let priority_fee_lamports = sol_priority_fee_lamports(
                sol_compute_unit_price_microlamports.unwrap_or_default(),
                DEFAULT_SOL_COMPUTE_UNIT_LIMIT,
            );
            let fee_lamports = SOLANA_SIGNATURE_FEE_LAMPORTS.saturating_add(priority_fee_lamports);
            let max_spendable_lamports = balance_lamports.saturating_sub(fee_lamports);
            Ok(SendLimits {
                symbol: "SOL".to_owned(),
                balance_smallest: balance_lamports.to_string(),
                max_spendable_smallest: max_spendable_lamports.to_string(),
                fee_smallest: fee_lamports.to_string(),
                fee_asset_symbol: "SOL".to_owned(),
                reserve_smallest: rent_exempt_minimum_lamports.to_string(),
                decimals: 9,
            })
        }
        "USDT" | "USDC" => {
            let contract = match symbol.to_uppercase().as_str() {
                "USDT" => "0xdAC17F958D2ee523a2206206994597C13D831ec7",
                "USDC" => "0xA0b86991c6218b36c1d19D4a2e9Eb0cE3606eB48",
                _ => unreachable!(),
            };
            let eth_address = wallet.eth_address.clone();
            let eth_address_for_eth = eth_address.clone();
            let (token_result, eth_result, params_result) = futures::join!(
                fetch_erc20_balance_smallest(&eth_address, contract, &client),
                fetch_eth_balance_wei(&eth_address_for_eth, &client, &settings),
                fetch_eth_tx_params_with_settings(wallet.eth_address, &settings),
            );
            let token_balance = token_result?;
            let eth_balance_wei = eth_result?;
            let tx_params = params_result?;
            let gas_price = eth_max_fee_per_gas
                .as_deref()
                .and_then(|value| value.parse::<u128>().ok())
                .filter(|value| *value > 0)
                .unwrap_or_else(|| u128::from(tx_params.gas_price_wei));
            let fee_wei = gas_price * 65_000u128;
            let max_spendable = if eth_balance_wei >= fee_wei {
                token_balance
            } else {
                0
            };
            Ok(SendLimits {
                symbol: symbol.to_uppercase(),
                balance_smallest: token_balance.to_string(),
                max_spendable_smallest: max_spendable.to_string(),
                fee_smallest: fee_wei.to_string(),
                fee_asset_symbol: "ETH".to_owned(),
                reserve_smallest: "0".to_owned(),
                decimals: 6,
            })
        }
        other => Err(format!("unsupported asset for send limits: {other}")),
    }
}

#[tauri::command]
pub(crate) async fn fetch_btc_utxos(
    address: String,
    password: Option<ZeroizingPassword>,
) -> Result<Vec<Utxo>, String> {
    let settings = app_settings_from_optional_password(password);
    fetch_btc_utxos_with_settings(address, &settings).await
}

#[tauri::command]
pub(crate) async fn get_utxos(password: ZeroizingPassword) -> Result<Vec<Utxo>, String> {
    let password = password.into_inner();
    let settings = app_settings_from_password(&password);
    let manifest = vaulted_core::storage::load_wallet_manifest(clone_zeroizing_password(&password))
        .map_err(|err| err.to_string())?;
    let wallet = tauri::async_runtime::spawn_blocking({
        let password = clone_zeroizing_password(&password);
        move || vaulted_core::vaulted_get_addresses(password).map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| err.to_string())??;
    let addresses = tracked_btc_addresses(&password, wallet.btc_address);
    let mut utxos = fetch_btc_utxos_for_addresses(addresses, &settings).await?;
    for utxo in &mut utxos {
        utxo.label = manifest
            .utxo_labels
            .iter()
            .find(|entry| entry.txid == utxo.txid && entry.vout == utxo.vout)
            .map(|entry| entry.label.clone());
    }
    Ok(utxos)
}

#[tauri::command]
pub(crate) fn set_utxo_label(
    txid: String,
    vout: u32,
    label: String,
    password: ZeroizingPassword,
) -> Result<(), String> {
    vaulted_core::storage::set_utxo_label(&txid, vout, &label, password.into_inner())
        .map_err(|err| err.to_string())
}

async fn fetch_btc_utxos_with_settings(
    address: String,
    settings: &crate::AppSettings,
) -> Result<Vec<Utxo>, String> {
    let client = crate::net::http_client();
    let btc_rpc_url = rpc_url("BTC", settings);
    let response: serde_json::Value = client
        .get(format!("{btc_rpc_url}/address/{address}/utxo"))
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|err| err.to_string())?
        .json()
        .await
        .map_err(|err| err.to_string())?;

    Ok(response
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|entry| Utxo {
            txid: entry["txid"].as_str().unwrap_or_default().to_owned(),
            vout: entry["vout"].as_u64().unwrap_or_default() as u32,
            value: entry["value"].as_u64().unwrap_or_default(),
            address: Some(address.clone()),
            confirmations: entry["status"]["confirmed"]
                .as_bool()
                .map(|confirmed| if confirmed { 1 } else { 0 })
                .unwrap_or_default(),
            label: None,
        })
        .collect())
}

async fn fetch_btc_utxos_for_addresses(
    addresses: Vec<String>,
    settings: &crate::AppSettings,
) -> Result<Vec<Utxo>, String> {
    let mut by_outpoint = HashMap::new();
    for address in unique_addresses(addresses) {
        for utxo in fetch_btc_utxos_with_settings(address, settings).await? {
            by_outpoint.insert((utxo.txid.clone(), utxo.vout), utxo);
        }
    }
    Ok(by_outpoint.into_values().collect())
}

async fn fetch_ltc_utxos_for_address(
    address: String,
    settings: &crate::AppSettings,
) -> Result<Vec<vaulted_core::BtcUtxo>, String> {
    let client = crate::net::http_client();
    let ltc_rpc_url = rpc_url("LTC", settings);
    let response: serde_json::Value = client
        .get(format!(
            "{ltc_rpc_url}/addrs/{address}/full?unspentOnly=true"
        ))
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|err| err.to_string())?
        .json()
        .await
        .map_err(|err| err.to_string())?;

    Ok(response["txrefs"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|entry| vaulted_core::BtcUtxo {
            txid: entry["tx_hash"].as_str().unwrap_or_default().to_owned(),
            vout: entry["tx_output_n"].as_u64().unwrap_or_default() as u32,
            value: entry["value"].as_u64().unwrap_or_default(),
            address: Some(address.clone()),
        })
        .collect())
}

async fn fetch_ltc_utxos_for_addresses(
    addresses: Vec<String>,
    settings: &crate::AppSettings,
) -> Result<Vec<vaulted_core::BtcUtxo>, String> {
    let mut by_outpoint = HashMap::new();
    for address in unique_addresses(addresses) {
        for utxo in fetch_ltc_utxos_for_address(address, settings).await? {
            by_outpoint.insert((utxo.txid.clone(), utxo.vout), utxo);
        }
    }
    Ok(by_outpoint.into_values().collect())
}

#[tauri::command]
pub(crate) async fn fetch_btc_fee(password: Option<ZeroizingPassword>) -> Result<u64, String> {
    let settings = app_settings_from_optional_password(password);
    fetch_btc_fee_with_settings(&settings).await
}

async fn fetch_btc_fee_with_settings(settings: &crate::AppSettings) -> Result<u64, String> {
    let client = crate::net::http_client();
    let btc_rpc_url = rpc_url("BTC", settings);
    let response: serde_json::Value = client
        .get(format!("{btc_rpc_url}/v1/fees/recommended"))
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|err| err.to_string())?
        .json()
        .await
        .map_err(|err| err.to_string())?;

    response["halfHourFee"]
        .as_u64()
        .filter(|fee| *fee > 0)
        .ok_or_else(|| "missing bitcoin fee estimate".to_owned())
}

#[tauri::command]
pub(crate) async fn get_btc_fee_tiers(
    password: Option<ZeroizingPassword>,
) -> Result<BtcFeeTiers, String> {
    let settings = app_settings_from_optional_password(password);
    let client = crate::net::http_client();
    let btc_rpc_url = rpc_url("BTC", &settings);
    let response: serde_json::Value = client
        .get(format!("{btc_rpc_url}/v1/fees/recommended"))
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|err| err.to_string())?
        .json()
        .await
        .map_err(|err| err.to_string())?;

    let fast = response["fastestFee"].as_u64().unwrap_or_default().max(1);
    let medium = response["halfHourFee"].as_u64().unwrap_or(fast).max(1);
    let slow = response["hourFee"].as_u64().unwrap_or(medium).max(1);
    Ok(BtcFeeTiers { fast, medium, slow })
}

fn parse_hex_u128(value: &str, field: &str) -> Result<u128, String> {
    u128::from_str_radix(value.trim_start_matches("0x"), 16).map_err(|_| format!("invalid {field}"))
}

fn percentile(sorted: &[u64], numerator: usize, denominator: usize) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let index = ((sorted.len() - 1) * numerator) / denominator;
    sorted[index]
}

fn eth_fee_tier_from(base_fee: u128, tip: u128, multiplier: u128) -> EthFeeTier {
    let tip = tip.max(1_000_000_000);
    let cap = base_fee
        .saturating_mul(multiplier)
        .saturating_add(tip)
        .max(tip);
    EthFeeTier {
        tip: tip.to_string(),
        cap: cap.to_string(),
    }
}

#[tauri::command]
pub(crate) async fn get_eth_fee_tiers(
    password: Option<ZeroizingPassword>,
) -> Result<EthFeeTiers, String> {
    let settings = app_settings_from_optional_password(password);
    let eth_rpc_url = rpc_url("ETH", &settings);
    let client = crate::net::http_client();
    let priority_request = client
        .post(&eth_rpc_url)
        .header("Accept", "application/json")
        .json(&serde_json::json!({
            "jsonrpc": "2.0",
            "method": "eth_maxPriorityFeePerGas",
            "params": [],
            "id": 1,
        }))
        .send();
    let history_request = client
        .post(&eth_rpc_url)
        .header("Accept", "application/json")
        .json(&serde_json::json!({
            "jsonrpc": "2.0",
            "method": "eth_feeHistory",
            "params": [20, "latest", [25, 50, 75]],
            "id": 1,
        }))
        .send();

    let (priority_raw, history_raw) = futures::join!(priority_request, history_request);
    let priority_response: serde_json::Value = priority_raw
        .map_err(|err| err.to_string())?
        .json()
        .await
        .map_err(|err| err.to_string())?;
    let history_response: serde_json::Value = history_raw
        .map_err(|err| err.to_string())?
        .json()
        .await
        .map_err(|err| err.to_string())?;

    if let Some(error) = history_response.get("error") {
        return Err(error.to_string());
    }

    let fallback_tip = priority_response["result"]
        .as_str()
        .and_then(|value| parse_hex_u128(value, "max priority fee").ok())
        .unwrap_or(1_500_000_000);
    let base_fees = history_response["result"]["baseFeePerGas"]
        .as_array()
        .ok_or_else(|| "missing eth base fee history".to_owned())?;
    let base_fee = base_fees
        .last()
        .and_then(|value| value.as_str())
        .map(|value| parse_hex_u128(value, "base fee"))
        .transpose()?
        .unwrap_or(0);

    let mut slow_tips = Vec::new();
    let mut medium_tips = Vec::new();
    let mut fast_tips = Vec::new();
    for reward_row in history_response["result"]["reward"]
        .as_array()
        .cloned()
        .unwrap_or_default()
    {
        let rewards = reward_row.as_array().cloned().unwrap_or_default();
        if let Some(value) = rewards.first().and_then(|value| value.as_str()) {
            slow_tips.push(parse_hex_u128(value, "slow reward")?);
        }
        if let Some(value) = rewards.get(1).and_then(|value| value.as_str()) {
            medium_tips.push(parse_hex_u128(value, "medium reward")?);
        }
        if let Some(value) = rewards.get(2).and_then(|value| value.as_str()) {
            fast_tips.push(parse_hex_u128(value, "fast reward")?);
        }
    }

    let average_tip = |tips: Vec<u128>| -> u128 {
        if tips.is_empty() {
            fallback_tip
        } else {
            tips.iter().copied().sum::<u128>() / tips.len() as u128
        }
    };

    Ok(EthFeeTiers {
        fast: eth_fee_tier_from(base_fee, average_tip(fast_tips).max(fallback_tip), 3),
        medium: eth_fee_tier_from(base_fee, average_tip(medium_tips), 2),
        slow: eth_fee_tier_from(base_fee, average_tip(slow_tips), 1),
    })
}

fn sol_priority_fee_lamports(
    compute_unit_price_microlamports: u64,
    compute_unit_limit: u32,
) -> u64 {
    ((compute_unit_price_microlamports as u128 * compute_unit_limit as u128) / 1_000_000u128)
        .try_into()
        .unwrap_or(u64::MAX)
}

#[tauri::command]
pub(crate) async fn get_sol_priority_fee_tiers(
    password: Option<ZeroizingPassword>,
) -> Result<SolPriorityFeeTiers, String> {
    let settings = app_settings_from_optional_password(password);
    let sol_rpc_url = rpc_url("SOL", &settings);
    let client = crate::net::http_client();
    let response: serde_json::Value = client
        .post(sol_rpc_url)
        .header("Accept", "application/json")
        .json(&serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "getRecentPrioritizationFees",
            "params": [],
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

    let mut fees = response["result"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|entry| entry["prioritizationFee"].as_u64())
        .collect::<Vec<_>>();
    fees.sort_unstable();
    Ok(SolPriorityFeeTiers {
        slow: percentile(&fees, 25, 100),
        medium: percentile(&fees, 50, 100),
        fast: percentile(&fees, 75, 100),
    })
}

#[tauri::command]
pub(crate) async fn fetch_eth_tx_params(
    address: String,
    password: Option<ZeroizingPassword>,
) -> Result<EthTxParams, String> {
    let settings = app_settings_from_optional_password(password);
    fetch_eth_tx_params_with_settings(address, &settings).await
}

async fn fetch_eth_tx_params_with_settings(
    address: String,
    settings: &crate::AppSettings,
) -> Result<EthTxParams, String> {
    let client = crate::net::http_client();
    let eth_rpc_url = rpc_url("ETH", settings);

    let nonce_request = client
        .post(&eth_rpc_url)
        .header("Accept", "application/json")
        .json(&serde_json::json!({
          "jsonrpc": "2.0",
          "method": "eth_getTransactionCount",
          "params": [address, "pending"],
          "id": 1,
        }))
        .send();

    let gas_request = client
        .post(&eth_rpc_url)
        .header("Accept", "application/json")
        .json(&serde_json::json!({
          "jsonrpc": "2.0",
          "method": "eth_gasPrice",
          "params": [],
          "id": 1,
        }))
        .send();

    let (nonce_raw, gas_raw) = futures::join!(nonce_request, gas_request);
    let nonce_response: serde_json::Value = nonce_raw
        .map_err(|err| err.to_string())?
        .json()
        .await
        .map_err(|err| err.to_string())?;
    let gas_response: serde_json::Value = gas_raw
        .map_err(|err| err.to_string())?
        .json()
        .await
        .map_err(|err| err.to_string())?;

    if let Some(error) = nonce_response.get("error") {
        return Err(error.to_string());
    }
    if let Some(error) = gas_response.get("error") {
        return Err(error.to_string());
    }

    let nonce_hex = nonce_response["result"]
        .as_str()
        .ok_or_else(|| "missing eth nonce".to_owned())?;
    let gas_hex = gas_response["result"]
        .as_str()
        .ok_or_else(|| "missing eth gas price".to_owned())?;
    let nonce = u64::from_str_radix(nonce_hex.trim_start_matches("0x"), 16)
        .map_err(|_| "invalid eth nonce".to_owned())?;
    let gas_price_wei = u64::from_str_radix(gas_hex.trim_start_matches("0x"), 16)
        .map_err(|_| "invalid eth gas price".to_owned())?;
    if gas_price_wei == 0 {
        return Err("eth gas price cannot be zero".to_owned());
    }

    Ok(EthTxParams {
        nonce,
        gas_price_wei,
        chain_id: 1,
    })
}

#[tauri::command]
pub(crate) async fn broadcast_sol_tx(
    session_token: String,
    recipient: String,
    amount_sol: String,
    compute_unit_price_microlamports: Option<u64>,
    fiat_value_at_time: Option<String>,
    session: tauri::State<'_, SessionState>,
    app_handle: tauri::AppHandle,
) -> Result<String, String> {
    let password = password_from_session(&session_token, &session)?;
    let compute_price = compute_unit_price_microlamports.unwrap_or_default();
    let priority_fee = sol_priority_fee_lamports(compute_price, DEFAULT_SOL_COMPUTE_UNIT_LIMIT);
    confirm_native_send(
        app_handle,
        "SOL",
        &amount_sol,
        &recipient,
        Some(format!(
            "Network fee: {:.9} SOL\nPriority fee: {:.9} SOL\nCompute unit price: {} microlamports/CU",
            SOLANA_SIGNATURE_FEE_LAMPORTS as f64 / 1_000_000_000.0,
            priority_fee as f64 / 1_000_000_000.0,
            compute_price
        )),
    )
    .await?;
    broadcast_sol_tx_with_password(
        password,
        recipient,
        amount_sol,
        compute_unit_price_microlamports,
        fiat_value_at_time,
    )
    .await
}

pub(crate) async fn broadcast_sol_tx_with_password(
    password: Zeroizing<String>,
    recipient: String,
    amount_sol: String,
    compute_unit_price_microlamports: Option<u64>,
    fiat_value_at_time: Option<String>,
) -> Result<String, String> {
    let recipient_address = recipient.clone();
    let lamports = sol_decimal_to_lamports(&amount_sol)?;
    let settings = app_settings_from_password(&password);
    let password_for_address_lookup = clone_zeroizing_password(&password);
    let password_for_history = clone_zeroizing_password(&password);
    let wallet = tauri::async_runtime::spawn_blocking(move || {
        vaulted_core::vaulted_get_addresses(password_for_address_lookup)
            .map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| err.to_string())??;

    let client = crate::net::http_client();
    let balance_lamports =
        fetch_sol_balance_lamports(&wallet.sol_address, &client, &settings).await?;
    let rent_exempt_minimum_lamports = fetch_sol_rent_exempt_minimum(&client, &settings).await?;
    let compute_unit_price_microlamports = compute_unit_price_microlamports.unwrap_or_default();
    let priority_fee_lamports = sol_priority_fee_lamports(
        compute_unit_price_microlamports,
        DEFAULT_SOL_COMPUTE_UNIT_LIMIT,
    );
    let network_fee_lamports = SOLANA_SIGNATURE_FEE_LAMPORTS.saturating_add(priority_fee_lamports);
    let remaining_lamports = balance_lamports
        .saturating_sub(lamports)
        .saturating_sub(network_fee_lamports);

    if lamports.saturating_add(network_fee_lamports) > balance_lamports {
        return Err(format!(
            "Insufficient SOL. Available to send: {:.9} SOL after network fee.",
            balance_lamports.saturating_sub(network_fee_lamports) as f64 / 1_000_000_000.0
        ));
    }

    if remaining_lamports > 0 && remaining_lamports < rent_exempt_minimum_lamports {
        return Err(format!(
            "This amount would leave too little SOL for rent. Send at most {:.9} SOL or leave at least {:.9} SOL in the wallet.",
            balance_lamports.saturating_sub(network_fee_lamports) as f64 / 1_000_000_000.0,
            rent_exempt_minimum_lamports as f64 / 1_000_000_000.0
        ));
    }

    let blockhash_response: serde_json::Value = client
        .post(rpc_url("SOL", &settings))
        .header("Accept", "application/json")
        .json(&serde_json::json!({
          "jsonrpc": "2.0",
          "id": 1,
          "method": "getLatestBlockhash",
          "params": [],
        }))
        .send()
        .await
        .map_err(|err| err.to_string())?
        .json()
        .await
        .map_err(|err| err.to_string())?;

    let recent_blockhash = blockhash_response["result"]["value"]["blockhash"]
        .as_str()
        .ok_or_else(|| "missing recent blockhash".to_owned())?
        .to_owned();

    let signed_tx = tauri::async_runtime::spawn_blocking(move || {
        vaulted_core::vaulted_sign_solana_transfer_with_priority_fee(
            password,
            recipient,
            lamports,
            recent_blockhash,
            compute_unit_price_microlamports,
            DEFAULT_SOL_COMPUTE_UNIT_LIMIT,
        )
        .map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| err.to_string())??;

    let response: serde_json::Value = client
        .post(rpc_url("SOL", &settings))
        .header("Accept", "application/json")
        .json(&serde_json::json!({
          "jsonrpc": "2.0",
          "id": 1,
          "method": "sendTransaction",
          "params": [signed_tx, { "encoding": "base58" }],
        }))
        .send()
        .await
        .map_err(|err| err.to_string())?
        .json()
        .await
        .map_err(|err| err.to_string())?;

    if let Some(error) = response.get("error") {
        return Err(format_sol_broadcast_error(
            error,
            balance_lamports,
            rent_exempt_minimum_lamports,
        ));
    }

    let txid = response["result"]
        .as_str()
        .ok_or_else(|| "missing solana signature".to_owned())?
        .to_owned();

    persist_transaction(
        Transaction {
            tx_type: "sent".to_owned(),
            symbol: "SOL".to_owned(),
            amount: amount_sol,
            address: recipient_address,
            timestamp: unix_timestamp(),
            tx_id: txid.clone(),
            fee: format!("{:.9}", network_fee_lamports as f64 / 1_000_000_000.0),
            status: "pending".to_owned(),
            network: "Solana".to_owned(),
            label: None,
            cost_basis_fiat: fiat_value_at_time
                .as_deref()
                .and_then(|value| value.parse::<f64>().ok()),
            fiat_value_at_time,
        },
        password_for_history,
    )?;

    Ok(txid)
}

#[tauri::command]
pub(crate) async fn broadcast_ltc_tx(
    session_token: String,
    recipient: String,
    amount_ltc: String,
    fiat_value_at_time: Option<String>,
    session: tauri::State<'_, SessionState>,
    app_handle: tauri::AppHandle,
) -> Result<String, String> {
    let password = password_from_session(&session_token, &session)?;
    confirm_native_send(
        app_handle,
        "LTC",
        &amount_ltc,
        &recipient,
        Some("Network fee: 0.00002000 LTC".to_owned()),
    )
    .await?;
    broadcast_ltc_tx_with_password(password, recipient, amount_ltc, fiat_value_at_time).await
}

pub(crate) async fn broadcast_ltc_tx_with_password(
    password: Zeroizing<String>,
    recipient: String,
    amount_ltc: String,
    fiat_value_at_time: Option<String>,
) -> Result<String, String> {
    let recipient_address = recipient.clone();
    let amount_sat = ltc_decimal_to_satoshi(&amount_ltc)?;
    let settings = app_settings_from_password(&password);
    let password_for_address_lookup = clone_zeroizing_password(&password);
    let password_for_history = clone_zeroizing_password(&password);
    let wallet = tauri::async_runtime::spawn_blocking(move || {
        vaulted_core::vaulted_get_addresses(password_for_address_lookup)
            .map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| err.to_string())??;

    let client = crate::net::http_client();
    let ltc_rpc_url = rpc_url("LTC", &settings);
    let addresses = tracked_ltc_addresses(&password, wallet.ltc_address);
    let utxos = fetch_ltc_utxos_for_addresses(addresses, &settings).await?;
    if utxos.is_empty() {
        return Err("No spendable LTC UTXOs available".to_owned());
    }

    let fee_sat = 2_000u64;
    let raw_tx = tauri::async_runtime::spawn_blocking(move || {
        vaulted_core::vaulted_build_and_sign_ltc_tx(password, utxos, recipient, amount_sat, fee_sat)
            .map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| err.to_string())??;

    let push_response: serde_json::Value = client
        .post(format!("{ltc_rpc_url}/txs/push"))
        .header("Accept", "application/json")
        .json(&serde_json::json!({ "tx": raw_tx }))
        .send()
        .await
        .map_err(|err| err.to_string())?
        .json()
        .await
        .map_err(|err| err.to_string())?;

    if let Some(error) = push_response.get("error") {
        return Err(error.to_string());
    }

    let txid = push_response["tx"]["hash"]
        .as_str()
        .or_else(|| push_response["tx"]["hash"].as_str())
        .ok_or_else(|| "missing litecoin txid".to_owned())?
        .to_owned();

    persist_transaction(
        Transaction {
            tx_type: "sent".to_owned(),
            symbol: "LTC".to_owned(),
            amount: amount_ltc,
            address: recipient_address,
            timestamp: unix_timestamp(),
            tx_id: txid.clone(),
            fee: format!("{:.8}", fee_sat as f64 / 100_000_000.0),
            status: "pending".to_owned(),
            network: "Litecoin".to_owned(),
            label: None,
            cost_basis_fiat: fiat_value_at_time
                .as_deref()
                .and_then(|value| value.parse::<f64>().ok()),
            fiat_value_at_time,
        },
        password_for_history,
    )?;

    Ok(txid)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn broadcast_eth_erc20_tx(
    session_token: String,
    recipient: String,
    amount: String,
    symbol: String,
    max_priority_fee_per_gas: Option<String>,
    max_fee_per_gas: Option<String>,
    fiat_value_at_time: Option<String>,
    session: tauri::State<'_, SessionState>,
    app_handle: tauri::AppHandle,
) -> Result<String, String> {
    let password = password_from_session(&session_token, &session)?;
    confirm_native_send(
        app_handle,
        &symbol.to_uppercase(),
        &amount,
        &recipient,
        Some(eth_fee_confirmation_details(
            &max_priority_fee_per_gas,
            &max_fee_per_gas,
        )),
    )
    .await?;
    broadcast_eth_erc20_tx_with_password(
        password,
        recipient,
        amount,
        symbol,
        max_priority_fee_per_gas,
        max_fee_per_gas,
        fiat_value_at_time,
    )
    .await
}

pub(crate) async fn broadcast_eth_erc20_tx_with_password(
    password: Zeroizing<String>,
    recipient: String,
    amount: String,
    symbol: String,
    max_priority_fee_per_gas: Option<String>,
    max_fee_per_gas: Option<String>,
    fiat_value_at_time: Option<String>,
) -> Result<String, String> {
    let recipient_address = recipient.clone();
    let token_contract = match symbol.to_uppercase().as_str() {
        "USDT" => "0xdAC17F958D2ee523a2206206994597C13D831ec7",
        "USDC" => "0xA0b86991c6218b36c1d19D4a2e9Eb0cE3606eB48",
        _ => return Err(format!("unsupported ERC-20 token: {symbol}")),
    };

    let amount_smallest = erc20_decimal_to_smallest(&amount, 6)?;
    let settings = app_settings_from_password(&password);
    let password_for_address_lookup = clone_zeroizing_password(&password);
    let password_for_history = clone_zeroizing_password(&password);
    let wallet = tauri::async_runtime::spawn_blocking(move || {
        vaulted_core::vaulted_get_addresses(password_for_address_lookup)
            .map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| err.to_string())??;

    let tx_params =
        fetch_eth_tx_params_with_settings(wallet.eth_address.clone(), &settings).await?;
    let max_priority_fee_per_gas = max_priority_fee_per_gas
        .as_deref()
        .and_then(|value| value.parse::<u128>().ok())
        .filter(|value| *value > 0)
        .unwrap_or(tx_params.gas_price_wei as u128);
    let max_fee_per_gas = max_fee_per_gas
        .as_deref()
        .and_then(|value| value.parse::<u128>().ok())
        .filter(|value| *value > 0)
        .unwrap_or(tx_params.gas_price_wei as u128);
    let signed_tx = tauri::async_runtime::spawn_blocking(move || {
        vaulted_core::vaulted_sign_erc20_transfer_eip1559(
            password,
            token_contract,
            recipient,
            amount_smallest,
            tx_params.nonce,
            max_priority_fee_per_gas,
            max_fee_per_gas,
            tx_params.chain_id,
        )
        .map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| err.to_string())??;

    let client = crate::net::http_client();
    let response: serde_json::Value = client
        .post(rpc_url("ETH", &settings))
        .header("Accept", "application/json")
        .json(&serde_json::json!({
          "jsonrpc": "2.0",
          "method": "eth_sendRawTransaction",
          "params": [format!("0x{signed_tx}")],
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

    let txid = response["result"]
        .as_str()
        .ok_or_else(|| "missing erc20 transaction hash".to_owned())?
        .to_owned();

    persist_transaction(
        Transaction {
            tx_type: "sent".to_owned(),
            symbol: symbol.to_uppercase(),
            amount,
            address: recipient_address,
            timestamp: unix_timestamp(),
            tx_id: txid.clone(),
            fee: "pending".to_owned(),
            status: "pending".to_owned(),
            network: "Ethereum".to_owned(),
            label: None,
            cost_basis_fiat: fiat_value_at_time
                .as_deref()
                .and_then(|value| value.parse::<f64>().ok()),
            fiat_value_at_time,
        },
        password_for_history,
    )?;

    Ok(txid)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn broadcast_btc_tx(
    session_token: String,
    recipient: String,
    amount_sat: u64,
    fee_rate_sat_per_vb: Option<u64>,
    selected_utxos: Option<Vec<UtxoRef>>,
    fiat_value_at_time: Option<String>,
    session: tauri::State<'_, SessionState>,
    app_handle: tauri::AppHandle,
) -> Result<String, String> {
    let password = password_from_session(&session_token, &session)?;
    confirm_native_send(
        app_handle,
        "BTC",
        &format!("{:.8}", amount_sat as f64 / 100_000_000.0),
        &recipient,
        Some(format!(
            "Fee rate: {}",
            fee_rate_sat_per_vb
                .map(|fee| format!("{fee} sat/vB"))
                .unwrap_or_else(|| "auto from RPC estimate".to_owned())
        )),
    )
    .await?;
    broadcast_btc_tx_with_password(
        password,
        recipient,
        amount_sat,
        fee_rate_sat_per_vb,
        selected_utxos,
        fiat_value_at_time,
    )
    .await
}

pub(crate) async fn broadcast_btc_tx_with_password(
    password: Zeroizing<String>,
    recipient: String,
    amount_sat: u64,
    fee_rate_sat_per_vb: Option<u64>,
    selected_utxos: Option<Vec<UtxoRef>>,
    fiat_value_at_time: Option<String>,
) -> Result<String, String> {
    let recipient_address = recipient.clone();
    let settings = app_settings_from_password(&password);
    let password_for_address_lookup = clone_zeroizing_password(&password);
    let password_for_history = clone_zeroizing_password(&password);
    let wallet = tauri::async_runtime::spawn_blocking(move || {
        vaulted_core::vaulted_get_addresses(password_for_address_lookup)
            .map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| err.to_string())??;

    let addresses = tracked_btc_addresses(&password, wallet.btc_address.clone());
    let mut utxos = fetch_btc_utxos_for_addresses(addresses, &settings).await?;
    if let Some(selected) = selected_utxos {
        utxos.retain(|utxo| {
            selected
                .iter()
                .any(|item| item.txid == utxo.txid && item.vout == utxo.vout)
        });
    }
    if utxos.is_empty() {
        return Err("No spendable UTXOs available".to_owned());
    }

    let fee_rate_sat_vb =
        fee_rate_sat_per_vb.unwrap_or(fetch_btc_fee_with_settings(&settings).await?);
    let raw_tx = tauri::async_runtime::spawn_blocking(move || {
        vaulted_core::vaulted_build_and_sign_btc_tx_with_fee_rate(
            password,
            utxos
                .into_iter()
                .map(|utxo| vaulted_core::BtcUtxo {
                    txid: utxo.txid,
                    vout: utxo.vout,
                    value: utxo.value,
                    address: utxo.address,
                })
                .collect(),
            recipient,
            amount_sat,
            fee_rate_sat_vb,
        )
        .map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| err.to_string())??;

    let client = crate::net::http_client();
    let response = client
        .post(format!("{}/tx", rpc_url("BTC", &settings)))
        .header("Content-Type", "text/plain")
        .body(raw_tx)
        .send()
        .await
        .map_err(|err| err.to_string())?;
    let status = response.status();
    let txid = response.text().await.map_err(|err| err.to_string())?;
    if !status.is_success() {
        return Err(txid);
    }

    let tx = Transaction {
        tx_type: "sent".to_owned(),
        symbol: "BTC".to_owned(),
        amount: format!("{:.8}", amount_sat as f64 / 100_000_000.0),
        address: recipient_address,
        timestamp: unix_timestamp(),
        tx_id: txid.clone(),
        fee: "pending".to_owned(),
        status: "pending".to_owned(),
        network: "Bitcoin".to_owned(),
        label: None,
        cost_basis_fiat: fiat_value_at_time
            .as_deref()
            .and_then(|value| value.parse::<f64>().ok()),
        fiat_value_at_time,
    };
    persist_transaction(tx, password_for_history)?;

    Ok(txid)
}

#[tauri::command]
pub(crate) async fn bump_btc_fee(
    _session_token: String,
    _original_txid: String,
    _fee_rate_sat_per_vb: u64,
) -> Result<String, String> {
    Err("RBF fee bumping is disabled until the app stores and reuses the original transaction inputs safely.".to_owned())
}

#[tauri::command]
pub(crate) async fn cpfp_btc_tx(
    _session_token: String,
    _parent_txid: String,
    _target_fee_rate_sat_per_vb: u64,
) -> Result<String, String> {
    Err("CPFP is disabled until change-output signing can select the exact child private key safely.".to_owned())
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn broadcast_eth_tx(
    session_token: String,
    recipient: String,
    amount_wei: String,
    max_priority_fee_per_gas: Option<String>,
    max_fee_per_gas: Option<String>,
    fiat_value_at_time: Option<String>,
    session: tauri::State<'_, SessionState>,
    app_handle: tauri::AppHandle,
) -> Result<String, String> {
    let password = password_from_session(&session_token, &session)?;
    let amount_eth = amount_wei
        .parse::<u128>()
        .map(|wei| {
            trim_trailing_zeroes_decimal(format!(
                "{:.18}",
                wei as f64 / 1_000_000_000_000_000_000.0
            ))
        })
        .unwrap_or_else(|_| amount_wei.clone());
    confirm_native_send(
        app_handle,
        "ETH",
        &amount_eth,
        &recipient,
        Some(eth_fee_confirmation_details(
            &max_priority_fee_per_gas,
            &max_fee_per_gas,
        )),
    )
    .await?;
    broadcast_eth_tx_with_password(
        password,
        recipient,
        amount_wei,
        max_priority_fee_per_gas,
        max_fee_per_gas,
        fiat_value_at_time,
    )
    .await
}

pub(crate) async fn broadcast_eth_tx_with_password(
    password: Zeroizing<String>,
    recipient: String,
    amount_wei: String,
    max_priority_fee_per_gas: Option<String>,
    max_fee_per_gas: Option<String>,
    fiat_value_at_time: Option<String>,
) -> Result<String, String> {
    let recipient_address = recipient.clone();
    let amount_for_history = amount_wei.clone();
    let settings = app_settings_from_password(&password);
    let password_for_address_lookup = clone_zeroizing_password(&password);
    let password_for_history = clone_zeroizing_password(&password);
    let wallet = tauri::async_runtime::spawn_blocking(move || {
        vaulted_core::vaulted_get_addresses(password_for_address_lookup)
            .map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| err.to_string())??;

    let tx_params =
        fetch_eth_tx_params_with_settings(wallet.eth_address.clone(), &settings).await?;
    let max_priority_fee_per_gas = max_priority_fee_per_gas
        .as_deref()
        .and_then(|value| value.parse::<u128>().ok())
        .filter(|value| *value > 0)
        .unwrap_or(tx_params.gas_price_wei as u128);
    let max_fee_per_gas = max_fee_per_gas
        .as_deref()
        .and_then(|value| value.parse::<u128>().ok())
        .filter(|value| *value > 0)
        .unwrap_or(tx_params.gas_price_wei as u128);
    let amount = amount_wei
        .parse::<u128>()
        .map_err(|err| format!("invalid amountWei: {err}"))?;

    let signed_tx = tauri::async_runtime::spawn_blocking(move || {
        vaulted_core::vaulted_sign_ethereum_transfer_eip1559(
            password,
            recipient,
            amount,
            tx_params.nonce,
            max_priority_fee_per_gas,
            max_fee_per_gas,
            tx_params.chain_id,
        )
        .map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| err.to_string())??;

    let client = crate::net::http_client();
    let response: serde_json::Value = client
        .post(rpc_url("ETH", &settings))
        .header("Accept", "application/json")
        .json(&serde_json::json!({
          "jsonrpc": "2.0",
          "method": "eth_sendRawTransaction",
          "params": [format!("0x{signed_tx}")],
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

    let txid = response["result"]
        .as_str()
        .map(|value| value.to_owned())
        .ok_or_else(|| "missing transaction hash".to_owned())?;

    let amount_wei_value = amount_for_history.parse::<u128>().unwrap_or_default();
    let whole = amount_wei_value / 10u128.pow(18);
    let fractional = amount_wei_value % 10u128.pow(18);
    let tx = Transaction {
        tx_type: "sent".to_owned(),
        symbol: "ETH".to_owned(),
        amount: format!("{whole}.{fractional:018}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned(),
        address: recipient_address,
        timestamp: unix_timestamp(),
        tx_id: txid.clone(),
        fee: "pending".to_owned(),
        status: "pending".to_owned(),
        network: "Ethereum".to_owned(),
        label: None,
        cost_basis_fiat: fiat_value_at_time
            .as_deref()
            .and_then(|value| value.parse::<f64>().ok()),
        fiat_value_at_time,
    };
    persist_transaction(tx, password_for_history)?;

    Ok(txid)
}

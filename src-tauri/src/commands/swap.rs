use tauri_plugin_shell::ShellExt;

use crate::commands::rpc::{
    broadcast_btc_tx_with_password, broadcast_eth_erc20_tx_with_password,
    broadcast_eth_tx_with_password, broadcast_ltc_tx_with_password, broadcast_sol_tx_with_password,
};
use crate::eth_decimal_to_wei_string;
use crate::net::parse_json_f64;
use crate::{SessionState, SwapBroadcastRequest, SwapOrder, SwapQuote};

#[tauri::command]
pub(crate) async fn fetch_swap_quote(
    from_symbol: String,
    to_symbol: String,
    amount: f64,
) -> Result<SwapQuote, String> {
    let from = normalize_swap_symbol(&from_symbol)?;
    let to = normalize_swap_symbol(&to_symbol)?;
    let client = crate::net::http_client();
    let response: serde_json::Value = client
        .get(format!("https://sideshift.ai/api/v2/pair/{from}/{to}"))
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|err| err.to_string())?
        .json()
        .await
        .map_err(|err| err.to_string())?;

    if let Some(error) = response.get("error") {
        return Err(error.to_string());
    }

    let rate = parse_json_f64(&response, "rate")?;
    let min_amount = parse_json_f64(&response, "min")?;
    let max_amount = parse_json_f64(&response, "max")?;

    Ok(SwapQuote {
        rate,
        estimated_receive: amount.max(0.0) * rate,
        min_amount,
        max_amount,
        from_symbol: from_symbol.to_uppercase(),
        to_symbol: to_symbol.to_uppercase(),
    })
}

#[tauri::command]
pub(crate) async fn create_swap_order(
    from_symbol: String,
    to_symbol: String,
    from_amount: f64,
    to_address: String,
    refund_address: String,
) -> Result<SwapOrder, String> {
    let deposit_coin = normalize_swap_symbol(&from_symbol)?.to_uppercase();
    let settle_coin = normalize_swap_symbol(&to_symbol)?.to_uppercase();
    let client = crate::net::http_client();
    let response: serde_json::Value = client
        .post("https://sideshift.ai/api/v2/shifts/fixed")
        .header("Accept", "application/json")
        .json(&serde_json::json!({
          "depositCoin": deposit_coin,
          "settleCoin": settle_coin,
          "depositAmount": format!("{from_amount}"),
          "settleAddress": to_address,
          "refundAddress": refund_address,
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

    Ok(SwapOrder {
        id: response["id"]
            .as_str()
            .ok_or_else(|| "missing shift id".to_owned())?
            .to_owned(),
        deposit_address: response["depositAddress"]
            .as_str()
            .ok_or_else(|| "missing deposit address".to_owned())?
            .to_owned(),
        deposit_amount: response["depositAmount"]
            .as_str()
            .ok_or_else(|| "missing deposit amount".to_owned())?
            .to_owned(),
        settle_amount: response["settleAmount"]
            .as_str()
            .ok_or_else(|| "missing settle amount".to_owned())?
            .to_owned(),
        expires_at: response["expiresAt"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
    })
}

#[tauri::command]
pub(crate) async fn get_swap_status(shift_id: String) -> Result<String, String> {
    let client = crate::net::http_client();
    let response: serde_json::Value = client
        .get(format!("https://sideshift.ai/api/v2/shifts/{shift_id}"))
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|err| err.to_string())?
        .json()
        .await
        .map_err(|err| err.to_string())?;

    if let Some(error) = response.get("error") {
        return Err(error.to_string());
    }

    response["status"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| "missing swap status".to_owned())
}

#[tauri::command]
pub(crate) async fn broadcast_swap_deposit(
    request: SwapBroadcastRequest,
    session: tauri::State<'_, SessionState>,
    app_handle: tauri::AppHandle,
) -> Result<String, String> {
    use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

    let password = session.password_for_token(&request.session_token)?;
    let asset = request.from_symbol.to_uppercase();
    let confirm_asset = asset.clone();
    let confirm_amount = request.amount.clone();
    let confirm_recipient = request.recipient.clone();
    let confirmed = tauri::async_runtime::spawn_blocking(move || {
        app_handle
            .dialog()
            .message(format!(
                "Send {confirm_amount} {confirm_asset} to swap deposit address:\n{confirm_recipient}"
            ))
            .title("Confirm swap deposit")
            .kind(MessageDialogKind::Warning)
            .buttons(MessageDialogButtons::OkCancelCustom(
                "Send".to_owned(),
                "Cancel".to_owned(),
            ))
            .blocking_show()
    })
    .await
    .map_err(|err| err.to_string())?;
    if !confirmed {
        return Err("transaction cancelled".to_owned());
    }

    match request.from_symbol.to_uppercase().as_str() {
        "BTC" => {
            let amount_sat = (request
                .amount
                .parse::<f64>()
                .map_err(|err| format!("invalid BTC amount: {err}"))?
                * 100_000_000.0)
                .floor() as u64;
            broadcast_btc_tx_with_password(
                password,
                request.recipient,
                amount_sat,
                None,
                None,
                None,
            )
            .await
        }
        "ETH" => {
            let amount_wei = eth_decimal_to_wei_string(&request.amount)?;
            broadcast_eth_tx_with_password(
                password,
                request.recipient,
                amount_wei,
                None,
                None,
                None,
            )
            .await
        }
        "SOL" => {
            broadcast_sol_tx_with_password(password, request.recipient, request.amount, None, None)
                .await
        }
        "LTC" => {
            broadcast_ltc_tx_with_password(password, request.recipient, request.amount, None).await
        }
        "USDT" | "USDC" => {
            let symbol = request.from_symbol.to_uppercase();
            broadcast_eth_erc20_tx_with_password(
                password,
                request.recipient,
                request.amount,
                symbol,
                None,
                None,
                None,
            )
            .await
        }
        other => Err(format!("Unsupported coin: {other}")),
    }
}

#[allow(deprecated)]
#[tauri::command]
pub(crate) fn open_external_swap(url: String, app_handle: tauri::AppHandle) -> Result<(), String> {
    validate_external_swap_url(&url)?;
    app_handle
        .shell()
        .open(url, None)
        .map_err(|err| err.to_string())
}

#[allow(deprecated)]
#[tauri::command]
pub(crate) fn open_external_transaction(
    url: String,
    app_handle: tauri::AppHandle,
) -> Result<(), String> {
    validate_external_transaction_url(&url)?;
    app_handle
        .shell()
        .open(url, None)
        .map_err(|err| err.to_string())
}

pub(crate) fn normalize_swap_symbol(symbol: &str) -> Result<String, String> {
    let normalized = symbol.trim().to_lowercase();
    match normalized.as_str() {
        "btc" | "eth" | "sol" | "ltc" | "usdt" | "usdc" => Ok(normalized),
        _ => Err(format!("unsupported swap asset: {symbol}")),
    }
}

pub(crate) fn validate_external_swap_url(url: &str) -> Result<(), String> {
    let parsed = reqwest::Url::parse(url).map_err(|_| "invalid swap url".to_owned())?;
    if parsed.scheme() != "https" {
        return Err("swap url must use https".to_owned());
    }

    match parsed.host_str() {
        Some("sideshift.ai") | Some("www.sideshift.ai") => Ok(()),
        _ => Err("unsupported swap host".to_owned()),
    }
}

pub(crate) fn validate_external_transaction_url(url: &str) -> Result<(), String> {
    let parsed = reqwest::Url::parse(url).map_err(|_| "invalid transaction url".to_owned())?;
    if parsed.scheme() != "https" {
        return Err("transaction url must use https".to_owned());
    }

    match parsed.host_str() {
        Some(host)
            if host == ["mempool", "space"].join(".")
                || host == "etherscan.io"
                || host == "solscan.io"
                || host == "blockchair.com" =>
        {
            Ok(())
        }
        _ => Err("unsupported transaction host".to_owned()),
    }
}

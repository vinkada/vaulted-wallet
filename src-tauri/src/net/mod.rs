use std::sync::{OnceLock, RwLock};

static SHARED_HTTP_CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
static SOCKS5_PROXY_URL: OnceLock<RwLock<Option<String>>> = OnceLock::new();

fn proxy_url() -> Option<String> {
    SOCKS5_PROXY_URL
        .get_or_init(|| RwLock::new(None))
        .read()
        .ok()
        .and_then(|guard| guard.clone())
}

pub(crate) fn set_socks5_proxy_url(url: Option<String>) {
    if let Ok(mut guard) = SOCKS5_PROXY_URL.get_or_init(|| RwLock::new(None)).write() {
        *guard = url.filter(|value| !value.trim().is_empty());
    }
}

pub(crate) fn http_client() -> reqwest::Client {
    if let Some(proxy) = proxy_url() {
        let mut builder = base_client_builder();
        if let Ok(proxy) = reqwest::Proxy::all(proxy) {
            builder = builder.proxy(proxy);
        }
        return builder
            .build()
            .expect("failed to build proxied reqwest client");
    }
    SHARED_HTTP_CLIENT
        .get_or_init(|| {
            base_client_builder()
                .build()
                .expect("failed to build reqwest client")
        })
        .clone()
}

pub(crate) fn get_rpc_url(chain: &str, settings: &crate::AppSettings) -> String {
    let (configured, fallback) = match chain {
        "BTC" => (
            settings.custom_rpc.btc_rpc_url.as_str(),
            "https://mempool.space/api",
        ),
        "ETH" => (
            settings.custom_rpc.eth_rpc_url.as_str(),
            "https://cloudflare-eth.com",
        ),
        "SOL" => (
            settings.custom_rpc.sol_rpc_url.as_str(),
            "https://api.mainnet-beta.solana.com",
        ),
        "LTC" => (
            settings.custom_rpc.ltc_rpc_url.as_str(),
            "https://api.blockcypher.com/v1/ltc/main",
        ),
        _ => ("", ""),
    };
    let trimmed = configured.trim();
    if trimmed.is_empty() {
        fallback.to_owned()
    } else {
        trimmed.trim_end_matches('/').to_owned()
    }
}

fn base_client_builder() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .pool_idle_timeout(std::time::Duration::from_secs(90))
        .user_agent("Vaulted/0.1 (+https://vaulted.local)")
}

pub(crate) fn parse_json_f64(value: &serde_json::Value, key: &str) -> Result<f64, String> {
    if let Some(number) = value.get(key).and_then(serde_json::Value::as_f64) {
        return Ok(number);
    }

    value
        .get(key)
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| format!("missing {key}"))?
        .parse::<f64>()
        .map_err(|_| format!("invalid {key}"))
}

pub(crate) fn parse_u128_field(value: &str, field: &str) -> Result<u128, String> {
    value
        .parse::<u128>()
        .map_err(|_| format!("invalid {field}"))
}

#[cfg(test)]
mod tests {
    use crate::{AppSettings, CustomRpcSettings};

    #[test]
    fn get_rpc_url_prefers_custom_settings_and_falls_back_when_empty() {
        let settings = AppSettings {
            enabled_tokens: Vec::new(),
            screenshot_protection: false,
            hide_balances: false,
            idle_timeout_minutes: 5,
            custom_rpc: CustomRpcSettings {
                btc_rpc_url: "https://btc.example/".to_owned(),
                eth_rpc_url: String::new(),
                sol_rpc_url: "https://sol.example".to_owned(),
                ltc_rpc_url: String::new(),
            },
            socks5_proxy_url: None,
        };

        assert_eq!(super::get_rpc_url("BTC", &settings), "https://btc.example");
        assert_eq!(
            super::get_rpc_url("ETH", &settings),
            super::get_rpc_url(
                "ETH",
                &AppSettings {
                    enabled_tokens: Vec::new(),
                    screenshot_protection: false,
                    hide_balances: false,
                    idle_timeout_minutes: 5,
                    custom_rpc: CustomRpcSettings::default(),
                    socks5_proxy_url: None,
                }
            )
        );
        assert_eq!(super::get_rpc_url("SOL", &settings), "https://sol.example");
        assert_eq!(
            super::get_rpc_url("LTC", &settings),
            super::get_rpc_url(
                "LTC",
                &AppSettings {
                    enabled_tokens: Vec::new(),
                    screenshot_protection: false,
                    hide_balances: false,
                    idle_timeout_minutes: 5,
                    custom_rpc: CustomRpcSettings::default(),
                    socks5_proxy_url: None,
                }
            )
        );
    }
}

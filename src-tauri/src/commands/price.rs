pub(crate) fn kraken_pair(symbol: &str) -> Option<&'static str> {
    match symbol.to_uppercase().as_str() {
        "BTC" => Some("XBTUSD"),
        "ETH" => Some("ETHUSD"),
        "SOL" => Some("SOLUSD"),
        "LTC" => Some("LTCUSD"),
        "USDT" => Some("USDTUSD"),
        "USDC" => Some("USDCUSD"),
        _ => None,
    }
}

#[tauri::command]
pub(crate) async fn fetch_chart(symbol: String, range: String) -> Result<Vec<(i64, f64)>, String> {
    let pair = kraken_pair(&symbol).ok_or_else(|| format!("unsupported chart symbol: {symbol}"))?;
    let interval = match range.as_str() {
        "1H" => 1,
        "1D" => 5,
        "1W" => 60,
        "1M" => 240,
        "YTD" => 1440,
        "ALL" => 10080,
        _ => 5,
    };
    let url = format!(
        "https://api.kraken.com/0/public/OHLC?pair={}&interval={interval}",
        urlencoding::encode(pair)
    );
    let client = crate::net::http_client();
    let response = client
        .get(&url)
        .header("Accept", "application/json")
        .timeout(std::time::Duration::from_secs(4))
        .send()
        .await;

    let data = match response {
        Ok(resp) if resp.status().is_success() => {
            resp.json::<serde_json::Value>().await.unwrap_or_default()
        }
        _ => serde_json::Value::Null,
    };

    let series = data["result"]
        .as_object()
        .and_then(|result| {
            result.iter().find_map(|(key, value)| {
                if key == "last" {
                    None
                } else {
                    value.as_array().cloned()
                }
            })
        })
        .unwrap_or_default();

    let mut points = series
        .into_iter()
        .filter_map(|entry| {
            let row = entry.as_array()?;
            if row.len() < 5 {
                return None;
            }
            let ts = row[0]
                .as_i64()
                .or_else(|| row[0].as_str().and_then(|v| v.parse::<i64>().ok()))?;
            let close = row[4]
                .as_f64()
                .or_else(|| row[4].as_str().and_then(|v| v.parse::<f64>().ok()))?;
            Some((ts * 1000, close))
        })
        .collect::<Vec<_>>();
    points.sort_by_key(|(ts, _)| *ts);
    Ok(points)
}

#[tauri::command]
pub(crate) async fn fetch_prices(symbols: Vec<String>) -> Result<serde_json::Value, String> {
    let client = crate::net::http_client();

    let fetches = symbols.into_iter().filter_map(|symbol| {
        let pair = kraken_pair(&symbol)?;
        let client = client.clone();
        Some(async move {
            let url = format!(
                "https://api.kraken.com/0/public/Ticker?pair={}",
                urlencoding::encode(pair)
            );
            let data: serde_json::Value = client
                .get(&url)
                .header("Accept", "application/json")
                .timeout(std::time::Duration::from_secs(4))
                .send()
                .await
                .ok()?
                .json()
                .await
                .ok()?;
            let ticker = data["result"]
                .as_object()
                .and_then(|result| {
                    result
                        .iter()
                        .find_map(|(_, value)| value.as_object().cloned())
                })
                .unwrap_or_default();
            let last = ticker
                .get("c")
                .and_then(|v| v.as_array())
                .and_then(|arr| arr.first())
                .and_then(|v| v.as_str())
                .and_then(|value| value.parse::<f64>().ok())
                .unwrap_or(0.0);
            let open = ticker
                .get("o")
                .and_then(|v| v.as_str())
                .and_then(|value| value.parse::<f64>().ok())
                .unwrap_or(last);
            let change = if open > 0.0 {
                ((last - open) / open) * 100.0
            } else {
                0.0
            };
            Some((
                symbol,
                serde_json::json!({
                  "usd": last,
                  "usd_24h_change": change,
                }),
            ))
        })
    });

    let mut result = serde_json::Map::new();
    for entry in futures::future::join_all(fetches)
        .await
        .into_iter()
        .flatten()
    {
        result.insert(entry.0, entry.1);
    }

    Ok(serde_json::Value::Object(result))
}

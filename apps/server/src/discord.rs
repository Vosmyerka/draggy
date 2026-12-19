use draggy_core::FinalEntry;

pub fn format_ms(ms: u64) -> String {
    let mins = ms / 60_000;
    let secs = (ms % 60_000) / 1_000;
    let millis = ms % 1_000;
    if mins > 0 {
        format!("{}:{:02}.{:03}", mins, secs, millis)
    } else {
        format!("{}.{:03}s", secs, millis)
    }
}

pub async fn post_results_to_discord(
    webhook_url: &str,
    track_name: &str,
    room_code: &str,
    results: &[FinalEntry],
) -> Result<(), String> {
    let mut lines = Vec::with_capacity(results.len() + 2);
    lines.push(format!("**DRAGGY Results — {}** (Room `{}`)", track_name, room_code));
    for r in results {
        let time_str = r
            .total_ms
            .map(format_ms)
            .unwrap_or_else(|| format!("{:?}", r.status));
        let valid_badge = if r.valid { "" } else { " ⚠️" };
        let extra = if let Some(dm) = &r.drag_metrics {
            let z100 = dm
                .zero_to_100_kph_ms
                .map(|v| format!(" | 0-100: {}", format_ms(v)))
                .unwrap_or_default();
            format!("{} | Max: {:.1} km/h", z100, dm.max_speed_kph)
        } else if let Some(bl) = r.best_lap_ms {
            format!(" | Best Lap: {}", format_ms(bl))
        } else {
            String::new()
        };
        lines.push(format!(
            "`P{}` **{}** — `{}`{}{}",
            r.position, r.name, time_str, extra, valid_badge
        ));
    }

    let payload = serde_json::json!({
        "content": lines.join("\n")
    });

    let client = reqwest::Client::new();
    let resp = client
        .post(webhook_url)
        .json(&payload)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("Discord webhook HTTP {}", resp.status()));
    }
    Ok(())
}

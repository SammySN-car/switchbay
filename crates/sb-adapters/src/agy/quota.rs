//! Extract vendor-reported Antigravity quota without deriving usage from an absolute balance.

use sb_protocol::QuotaWindow;
use serde_json::Value;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

pub struct Report {
    pub windows: Vec<QuotaWindow>,
    pub context_percent: Option<f64>,
    pub estimated_cost_usd: Option<f64>,
    pub api_key: bool,
}

impl Report {
    #[must_use]
    pub fn parse(payload: &Value, at: i64) -> Self {
        let quota = payload["quota"]
            .as_object()
            .or_else(|| payload["quotas"].as_object());
        let windows = quota
            .into_iter()
            .flatten()
            .filter_map(|(id, entry)| {
                if entry["disabled"] == true
                    || id.is_empty()
                    || !id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
                {
                    return None;
                }
                let used_percent = entry["remaining_fraction"]
                    .as_f64()
                    .filter(|n| (0.0..=1.0).contains(n))
                    .map(|n| (1.0 - n) * 100.0)?;
                Some(QuotaWindow {
                    id: id.clone(),
                    used_percent,
                    resets_at: reset(&entry["reset_time"]).or_else(|| {
                        entry["reset_in_seconds"]
                            .as_i64()
                            .filter(|seconds| *seconds >= 0)
                            .and_then(|seconds| at.checked_add(seconds.checked_mul(1000)?))
                    }),
                    window_minutes: None,
                    used_usd: None,
                    limit_usd: None,
                })
            })
            .collect();
        Self {
            windows,
            context_percent: payload["context_window"]["used_percentage"]
                .as_f64()
                .filter(|n| (0.0..=100.0).contains(n)),
            estimated_cost_usd: payload["cost"]["total_usd"]
                .as_f64()
                .filter(|n| n.is_finite() && *n >= 0.0),
            api_key: matches!(
                payload["auth_type"].as_str(),
                Some("gemini-api-key" | "gemini_api_key")
            ) || payload["error"]
                .as_str()
                .is_some_and(|e| e.to_ascii_lowercase().contains("gemini api key")),
        }
    }
}

fn reset(value: &Value) -> Option<i64> {
    value.as_i64().or_else(|| {
        let time = OffsetDateTime::parse(value.as_str()?, &Rfc3339).ok()?;
        i64::try_from(time.unix_timestamp_nanos() / 1_000_000).ok()
    })
}

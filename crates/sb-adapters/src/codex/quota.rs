//! Numeric quota fields from the Codex app-server (05 §3.5E).

use sb_protocol::{QuotaWindow, SessionTokens};
use serde_json::Value;

pub struct Limits {
    pub windows: Vec<QuotaWindow>,
    pub buckets: Vec<String>,
    pub replaces_all: bool,
    pub reached: bool,
    pub plan: Option<String>,
}

impl Limits {
    #[must_use]
    pub fn parse(payload: &Value, replaces_all: bool) -> Option<Self> {
        let primary = payload.get("rateLimits")?.as_object()?;
        let mut limits = Self {
            windows: Vec::new(),
            buckets: Vec::new(),
            replaces_all,
            reached: primary
                .get("rateLimitReachedType")
                .is_some_and(|value| !value.is_null()),
            plan: primary
                .get("planType")
                .and_then(Value::as_str)
                .map(str::to_owned),
        };
        if let Some(by_id) = payload["rateLimitsByLimitId"]
            .as_object()
            .filter(|map| !map.is_empty())
        {
            for (key, snapshot) in by_id {
                limits.push(snapshot, key);
            }
        } else {
            limits.push(&payload["rateLimits"], "codex");
        }
        Some(limits)
    }

    fn push(&mut self, snapshot: &Value, fallback: &str) {
        let bucket = snapshot["limitId"]
            .as_str()
            .filter(|value| !value.is_empty())
            .unwrap_or(fallback);
        if bucket.is_empty()
            || !bucket
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        {
            return;
        }
        self.buckets.push(bucket.into());
        self.reached |= !snapshot["rateLimitReachedType"].is_null();
        for kind in ["primary", "secondary"] {
            let value = &snapshot[kind];
            let Some(used_percent) = value["usedPercent"]
                .as_f64()
                .filter(|n| (0.0..=100.0).contains(n))
            else {
                continue;
            };
            let id = format!("{bucket}:{kind}");
            self.windows.retain(|window| window.id != id);
            self.windows.push(QuotaWindow {
                id,
                used_percent,
                resets_at: value["resetsAt"].as_i64().and_then(|s| s.checked_mul(1000)),
                window_minutes: value["windowDurationMins"]
                    .as_u64()
                    .and_then(|n| u32::try_from(n).ok()),
                used_usd: None,
                limit_usd: None,
            });
        }
        self.push_individual(&snapshot["individualLimit"], bucket);
    }

    /// Codex 0.177 `individualLimit` (a spend control, "Monthly limit" in Codex's `/status`).
    /// An `"unlimited"` cap reports 100 % remaining "for compatibility" and is skipped.
    fn push_individual(&mut self, limit: &Value, bucket: &str) {
        let Some(cap) = limit["limit"].as_str() else {
            return;
        };
        let Some(remaining) = limit["remainingPercent"]
            .as_f64()
            .filter(|n| (0.0..=100.0).contains(n))
        else {
            return;
        };
        let Ok(cap_amount) = cap.trim().parse::<f64>() else {
            return;
        };
        let usd = limit["unit"] == "usd";
        let id = format!("{bucket}:individual");
        self.windows.retain(|window| window.id != id);
        self.windows.push(QuotaWindow {
            id,
            used_percent: 100.0 - remaining,
            resets_at: limit["resetsAt"].as_i64().and_then(|s| s.checked_mul(1000)),
            window_minutes: None,
            used_usd: usd
                .then(|| limit["used"].as_str().and_then(|v| v.trim().parse().ok()))
                .flatten(),
            limit_usd: usd.then_some(cap_amount),
        });
    }
}

#[must_use]
pub fn tokens(params: &Value, session_id: &str) -> Option<SessionTokens> {
    let total = &params["tokenUsage"]["total"];
    Some(SessionTokens {
        session_id: session_id.into(),
        input: total["inputTokens"].as_u64()?,
        output: total["outputTokens"].as_u64()?,
        cached: total["cachedInputTokens"].as_u64()?,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::Limits;

    #[test]
    fn codex_limits_use_explicit_id_then_map_key_then_default() {
        let snapshot = json!({"primary":{"usedPercent":12}, "secondary":{"usedPercent":44}});
        let response = json!({"rateLimits":snapshot,"rateLimitsByLimitId":{
            "workspace":snapshot, "other":{"limitId":"review", "primary":{"usedPercent":88}},
        }});
        let limits = Limits::parse(&response, true).expect("read result");
        let ids: Vec<_> = limits
            .windows
            .iter()
            .map(|window| window.id.as_str())
            .collect();
        assert_eq!(
            ids,
            ["review:primary", "workspace:primary", "workspace:secondary"]
        );
        let update = Limits::parse(&json!({"rateLimits":snapshot}), false).expect("notification");
        assert_eq!(update.windows[0].id, "codex:primary");
    }
    /// Codex 0.177 `individualLimit` (a spend control). Codex's own `/status` labels spend
    /// limits "Monthly limit"; `primary`/`secondary` may be null alongside it.
    #[test]
    fn codex_individual_limit_becomes_a_window_unless_unlimited() {
        let response = json!({"rateLimits":{
            "primary":null, "secondary":null,
            "individualLimit":{"limit":"25.00","used":"5.00","remainingPercent":80,
                               "resetsAt":1_799_400_000_i64,"unit":"usd"},
        }});
        let limits = Limits::parse(&response, true).expect("read result");
        assert_eq!(limits.windows.len(), 1);
        let window = &limits.windows[0];
        assert_eq!(window.id, "codex:individual");
        assert!((window.used_percent - 20.0).abs() < f64::EPSILON);
        assert_eq!(window.resets_at, Some(1_799_400_000_000));
        assert_eq!(window.used_usd, Some(5.0));
        assert_eq!(window.limit_usd, Some(25.0));

        let credits = json!({"rateLimits":{"individualLimit":{
            "limit":"1000","used":"0","remainingPercent":100,"resetsAt":1_799_400_000_i64}}});
        let window = &Limits::parse(&credits, true).expect("credits").windows[0];
        assert!(window.used_percent.abs() < f64::EPSILON);
        assert_eq!((window.used_usd, window.limit_usd), (None, None));

        let unlimited = json!({"rateLimits":{"individualLimit":{
            "limit":"unlimited","used":"3","remainingPercent":100,"resetsAt":1_799_400_000_i64}}});
        assert_eq!(
            Limits::parse(&unlimited, true).expect("unlimited").windows,
            Vec::new()
        );
    }
}

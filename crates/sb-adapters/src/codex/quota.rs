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
}

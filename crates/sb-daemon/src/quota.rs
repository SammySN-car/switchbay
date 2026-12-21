//! Quota samples from official agent outputs (11 §1–2).

use std::collections::BTreeMap;

use sb_adapters::codex::quota::Limits;
use sb_config::QuotaConfig;
use sb_protocol::{
    AgentId, QuotaEntry, QuotaSource, QuotaStatus, QuotaWindow, SessionCostUsd, SessionTokens,
};
use sb_store::{Store, WriteOp};
use serde_json::Value;

const NOTIFY_INTERVAL_MS: i64 = 1000;

#[derive(Default)]
pub(crate) struct QuotaBook {
    profiles: BTreeMap<(AgentId, String), ProfileQuota>,
}

struct ProfileQuota {
    entry: QuotaEntry,
    notify_at: Option<i64>,
}

struct Sample {
    windows: Vec<QuotaWindow>,
    cost: Option<f64>,
    context: Option<f64>,
    /// `(input, cache read, output)` of the latest request, from `context_window.current_usage`.
    usage: Option<(u64, u64, u64)>,
}

/// Token counts of the latest request. `input` is everything the request sent that was not read
/// from the prompt cache (fresh input plus cache writes), so `cached / (input + cached)` is the
/// share of the prompt the cache served.
fn current_usage(payload: &Value) -> Option<(u64, u64, u64)> {
    let usage = &payload["context_window"]["current_usage"];
    let count = |key: &str| usage[key].as_u64();
    let fresh = count("input_tokens")?;
    let written = count("cache_creation_input_tokens").unwrap_or(0);
    let read = count("cache_read_input_tokens").unwrap_or(0);
    let output = count("output_tokens").unwrap_or(0);
    Some((fresh.saturating_add(written), read, output))
}

impl Sample {
    fn parse(payload: &Value) -> Self {
        let limits = &payload["rate_limits"];
        let windows = ["five_hour", "seven_day", "spend_limit"]
            .into_iter()
            .filter_map(|id| {
                let value = &limits[id];
                Some(QuotaWindow {
                    id: id.into(),
                    used_percent: percent(&value["used_percentage"])?,
                    resets_at: value["resets_at"]
                        .as_i64()
                        .and_then(|s| s.checked_mul(1000)),
                    window_minutes: None,
                    used_usd: nonnegative(&value["used_usd"]),
                    limit_usd: nonnegative(&value["limit_usd"]),
                })
            })
            .collect();
        Self {
            windows,
            cost: nonnegative(&payload["cost"]["total_cost_usd"]),
            context: percent(&payload["context_window"]["used_percentage"]),
            usage: current_usage(payload),
        }
    }

    fn persist(&self, store: &Store, session_id: &str, profile_id: &str, at: i64) {
        let writer = store.writer();
        let record = |window_id: &str, used_percent, resets_at, cost_usd| {
            let _ = writer.try_send(WriteOp::InsertQuotaSample {
                agent: "claude".into(),
                profile_id: profile_id.into(),
                session_id: Some(session_id.into()),
                at,
                source: "claude_statusline".into(),
                window_id: window_id.into(),
                used_percent,
                resets_at,
                window_minutes: None,
                cost_usd,
                tokens_json: None,
            });
        };
        for window in &self.windows {
            record(
                &window.id,
                Some(window.used_percent),
                window.resets_at,
                window.used_usd,
            );
        }
        if self.cost.is_some() || self.context.is_some() {
            record("session", self.context, None, self.cost);
        }
    }
}

fn percent(value: &Value) -> Option<f64> {
    value.as_f64().filter(|value| (0.0..=100.0).contains(value))
}

fn nonnegative(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .filter(|value| *value >= 0.0 && value.is_finite())
}

impl QuotaBook {
    fn codex_entry(&self, profile_id: &str) -> QuotaEntry {
        self.profiles
            .get(&(AgentId::Codex, profile_id.into()))
            .map_or_else(
                || QuotaEntry {
                    agent: AgentId::Codex,
                    profile_id: profile_id.into(),
                    status: QuotaStatus::Unknown,
                    windows: Vec::new(),
                    session_cost_usd: None,
                    tokens: None,
                    source: QuotaSource::CodexAppServer,
                    observed_at: None,
                    plan_type: None,
                    unknown_reason: Some("Codex reported no rate-limit windows".into()),
                },
                |profile| profile.entry.clone(),
            )
    }

    pub(crate) fn observe_codex_limits(
        &mut self,
        store: &Store,
        config: &QuotaConfig,
        session_id: &str,
        profile_id: &str,
        at: i64,
        limits: Limits,
    ) -> Option<LimitHit> {
        let writer = store.writer();
        for window in &limits.windows {
            let _ = writer.try_send(WriteOp::InsertQuotaSample {
                agent: "codex".into(),
                profile_id: profile_id.into(),
                session_id: Some(session_id.into()),
                at,
                source: "codex_app_server".into(),
                window_id: window.id.clone(),
                used_percent: Some(window.used_percent),
                resets_at: window.resets_at,
                window_minutes: window.window_minutes,
                cost_usd: None,
                tokens_json: None,
            });
        }
        let mut entry = self.codex_entry(profile_id);
        if limits.replaces_all {
            entry.windows.clear();
        } else {
            entry.windows.retain(|window| {
                window.id.split_once(':').is_none_or(|(bucket, _)| {
                    !limits.buckets.iter().any(|updated| updated == bucket)
                })
            });
        }
        entry.windows.extend(limits.windows);
        entry.status = if limits.reached {
            QuotaStatus::Limit
        } else {
            status(&entry.windows, config)
        };
        entry.observed_at = Some(at);
        entry.plan_type = limits.plan.or(entry.plan_type);
        self.record(entry, at)
    }

    pub(crate) fn observe_codex_tokens(
        &mut self,
        store: &Store,
        profile_id: &str,
        at: i64,
        tokens: SessionTokens,
    ) {
        let _ = store.writer().try_send(WriteOp::InsertQuotaSample {
            agent: "codex".into(),
            profile_id: profile_id.into(),
            session_id: Some(tokens.session_id.clone()),
            at,
            source: "codex_app_server".into(),
            window_id: "tokens".into(),
            used_percent: None,
            resets_at: None,
            window_minutes: None,
            cost_usd: None,
            tokens_json: serde_json::to_string(&tokens).ok(),
        });
        let mut entry = self.codex_entry(profile_id);
        let updated = entry.tokens.get_or_insert_with(Vec::new);
        updated.retain(|current| current.session_id != tokens.session_id);
        updated.push(tokens);
        self.record(entry, at);
    }

    pub(crate) fn observe_claude(
        &mut self,
        store: &Store,
        config: &QuotaConfig,
        session_id: &str,
        profile_id: &str,
        at: i64,
        payload: &Value,
    ) -> Option<LimitHit> {
        let sample = Sample::parse(payload);
        sample.persist(store, session_id, profile_id, at);
        let entry = QuotaEntry {
            agent: AgentId::Claude,
            profile_id: profile_id.into(),
            status: status(&sample.windows, config),
            windows: sample.windows,
            session_cost_usd: sample.cost.map(|usd| {
                vec![SessionCostUsd {
                    session_id: session_id.into(),
                    usd,
                }]
            }),
            tokens: sample.usage.map(|(input, cached, output)| {
                vec![SessionTokens {
                    session_id: session_id.into(),
                    input,
                    output,
                    cached,
                }]
            }),
            source: QuotaSource::ClaudeStatusline,
            observed_at: Some(at),
            unknown_reason: Some("Claude reported no rate-limit windows".into()),
            plan_type: None,
        };
        self.record(entry, at)
    }

    /// Gemini CLI's daily usage-limit dialog (API-key sign-in): the daily window is full
    /// until `resets_at`. Gemini reports no usage below the limit.
    pub(crate) fn observe_gemini_limit(
        &mut self,
        store: &Store,
        session_id: &str,
        profile_id: &str,
        at: i64,
        resets_at: i64,
    ) -> Option<LimitHit> {
        let _ = store.writer().try_send(WriteOp::InsertQuotaSample {
            agent: "gemini".into(),
            profile_id: profile_id.into(),
            session_id: Some(session_id.into()),
            at,
            source: "gemini_screen".into(),
            window_id: "daily".into(),
            used_percent: Some(100.0),
            resets_at: Some(resets_at),
            window_minutes: Some(1440),
            cost_usd: None,
            tokens_json: None,
        });
        self.record(
            QuotaEntry {
                agent: AgentId::Gemini,
                profile_id: profile_id.into(),
                status: QuotaStatus::Limit,
                windows: vec![QuotaWindow {
                    id: "daily".into(),
                    used_percent: 100.0,
                    resets_at: Some(resets_at),
                    window_minutes: Some(1440),
                    used_usd: None,
                    limit_usd: None,
                }],
                session_cost_usd: None,
                tokens: None,
                source: QuotaSource::GeminiScreen,
                observed_at: Some(at),
                unknown_reason: None,
                plan_type: None,
            },
            at,
        )
    }

    /// After a Gemini daily limit resets, the row goes back to unknown.
    pub(crate) fn expire_gemini(&mut self, at: i64) {
        for profile in self.profiles.values_mut() {
            let entry = &mut profile.entry;
            if entry.source == QuotaSource::GeminiScreen
                && !entry.windows.is_empty()
                && entry
                    .windows
                    .iter()
                    .all(|w| w.resets_at.is_some_and(|reset| reset <= at))
            {
                entry.windows.clear();
                entry.status = QuotaStatus::Unknown;
                entry.observed_at = Some(at);
                entry.unknown_reason = Some(
                    "Gemini's daily quota has reset; Gemini CLI reports usage only when it hits the limit"
                        .into(),
                );
                profile.notify_at = Some(at);
            }
        }
    }

    pub(crate) fn record(&mut self, mut entry: QuotaEntry, at: i64) -> Option<LimitHit> {
        let key = (entry.agent, entry.profile_id.clone());
        let previous = self.profiles.get(&key);
        if previous
            .and_then(|p| p.entry.observed_at)
            .is_some_and(|last| last > at)
        {
            return None;
        }
        if entry.status != QuotaStatus::Unknown {
            entry.unknown_reason = None;
        }
        let mut costs = previous
            .and_then(|p| p.entry.session_cost_usd.clone())
            .unwrap_or_default();
        for cost in entry.session_cost_usd.take().into_iter().flatten() {
            costs.retain(|existing| existing.session_id != cost.session_id);
            costs.push(cost);
        }
        entry.session_cost_usd = (!costs.is_empty()).then_some(costs);
        // Keep other sessions' token counts when this sample reports only its own.
        let mut tokens = previous
            .and_then(|p| p.entry.tokens.clone())
            .unwrap_or_default();
        for current in entry.tokens.take().into_iter().flatten() {
            tokens.retain(|existing| existing.session_id != current.session_id);
            tokens.push(current);
        }
        entry.tokens = (!tokens.is_empty()).then_some(tokens);
        let limit = (entry.status == QuotaStatus::Limit).then(|| LimitHit {
            resets_at: entry
                .windows
                .iter()
                .max_by(|a, b| a.used_percent.total_cmp(&b.used_percent))
                .and_then(|window| window.resets_at),
        });
        let notify_at = previous.and_then(|p| p.notify_at).or(Some(
            at + if entry.source == QuotaSource::ClaudeStatusline {
                NOTIFY_INTERVAL_MS
            } else {
                0
            },
        ));
        self.profiles.insert(key, ProfileQuota { entry, notify_at });
        limit
    }

    pub(crate) fn entries(&self) -> impl Iterator<Item = &QuotaEntry> {
        self.profiles.values().map(|p| &p.entry)
    }

    pub(crate) fn pending_notifications(&mut self, at: i64) -> Vec<QuotaEntry> {
        let mut entries = Vec::new();
        for profile in self.profiles.values_mut() {
            if profile.notify_at.is_some_and(|due| at >= due) {
                profile.notify_at = None;
                entries.push(profile.entry.clone());
            }
        }
        entries
    }
}

pub(crate) struct LimitHit {
    pub(crate) resets_at: Option<i64>,
}

pub(crate) fn persist_agy(
    store: &Store,
    entry: &QuotaEntry,
    session_id: &str,
    context: Option<f64>,
    at: i64,
) {
    let writer = store.writer();
    let source = if entry.source == QuotaSource::AgyUsage {
        "agy_usage"
    } else {
        "agy_title"
    };
    let record = |window_id: &str, used_percent, resets_at, cost_usd| {
        let _ = writer.try_send(WriteOp::InsertQuotaSample {
            agent: "agy".into(),
            profile_id: entry.profile_id.clone(),
            session_id: Some(session_id.into()),
            at,
            source: source.into(),
            window_id: window_id.into(),
            used_percent,
            resets_at,
            window_minutes: None,
            cost_usd,
            tokens_json: None,
        });
    };
    for window in &entry.windows {
        record(
            &window.id,
            Some(window.used_percent),
            window.resets_at,
            None,
        );
    }
    let cost = entry
        .session_cost_usd
        .as_ref()
        .and_then(|costs| costs.first())
        .map(|cost| cost.usd);
    if context.is_some() || cost.is_some() {
        record("session", context, None, cost);
    }
}

pub(crate) fn status(windows: &[QuotaWindow], config: &QuotaConfig) -> QuotaStatus {
    let Some(usage) = windows
        .iter()
        .map(|window| window.used_percent)
        .reduce(f64::max)
    else {
        return QuotaStatus::Unknown;
    };
    if usage >= f64::from(config.handoff_percent) {
        QuotaStatus::Limit
    } else if usage >= f64::from(config.warn_percent) {
        QuotaStatus::Warn
    } else {
        QuotaStatus::Ok
    }
}

#[cfg(test)]
mod usage_tests {
    use super::current_usage;
    use serde_json::json;

    #[test]
    fn claude_usage_counts_cache_writes_as_fresh_input_and_reads_as_cached() {
        let payload = json!({"context_window": {"current_usage": {
            "input_tokens": 120, "cache_creation_input_tokens": 880,
            "cache_read_input_tokens": 9000, "output_tokens": 250,
        }}});
        assert_eq!(current_usage(&payload), Some((1000, 9000, 250)));
    }

    #[test]
    fn missing_or_malformed_usage_is_ignored_and_absent_cache_fields_count_as_zero() {
        assert_eq!(current_usage(&json!({})), None);
        assert_eq!(
            current_usage(&json!({"context_window": {"current_usage": {"input_tokens": -1}}})),
            None
        );
        assert_eq!(
            current_usage(&json!({"context_window": {"current_usage": {"input_tokens": 7}}})),
            Some((7, 0, 0))
        );
    }
}

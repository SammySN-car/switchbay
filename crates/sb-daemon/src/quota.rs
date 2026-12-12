//! Quota samples from official agent outputs (11 §1–2).

use std::collections::BTreeMap;

use sb_config::QuotaConfig;
use sb_protocol::{AgentId, QuotaEntry, QuotaSource, QuotaStatus, QuotaWindow, SessionCostUsd};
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
            tokens: None,
            source: QuotaSource::ClaudeStatusline,
            observed_at: Some(at),
            unknown_reason: Some("Claude reported no rate-limit windows".into()),
            plan_type: None,
        };
        self.record(entry, at)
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

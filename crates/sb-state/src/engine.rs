//! Core state resolution engine (`06 §3–§7`).

use std::collections::{BTreeMap, BTreeSet};

use sb_protocol::{ErrorKind, NeedsYouKind, Source, StateName};
use serde::{Deserialize, Serialize};

/// Timeout and freshness configuration matching `config.toml [state]` (`06 §6`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StateConfig {
    /// Seconds before `Starting` with no claim degrades to `Unknown` (`20`).
    pub starting_timeout_s: u64,
    /// Milliseconds by which a >= 50 priority source must out-date a higher source to override (`2000`).
    pub override_grace_ms: i64,
    /// Hint claim TTL in seconds (`osc9`, `osc777`, `bell`) (`30`).
    pub hint_ttl_s: u64,
    /// Heuristic `Working` TTL in ms without new output (`1500`).
    pub heuristic_working_ttl_ms: u64,
    /// Quiet time before heuristic prompt pattern matching (`3000`).
    pub heuristic_quiet_ms: u64,
    /// Seconds in `Working` with no new claim or output before degrading to `Unknown` (`600`).
    pub working_unknown_after_s: u64,
    /// Seconds without a new claim before UI displays stale badge (`120`).
    pub stale_badge_after_s: u64,
    /// Settle window in ms after non-answer approval unlock (`1000`).
    pub approval_unlock_settle_ms: i64,
}

impl Default for StateConfig {
    fn default() -> Self {
        Self {
            starting_timeout_s: 20,
            override_grace_ms: 2000,
            hint_ttl_s: 30,
            heuristic_working_ttl_ms: 1500,
            heuristic_quiet_ms: 3000,
            working_unknown_after_s: 600,
            stale_badge_after_s: 120,
            approval_unlock_settle_ms: 1000,
        }
    }
}

/// Normative source priority (`06 §3`). Higher wins.
#[must_use]
pub const fn source_priority(source: Source) -> u8 {
    match source {
        Source::Process => 100,
        Source::User => 90,
        Source::Hook | Source::AppServer => 80,
        Source::StatusCmd | Source::AgentsJson => 60,
        Source::Title => 55,
        Source::Osc7501 => 50,
        Source::Osc9 | Source::Osc777 => 30,
        Source::Bell => 20,
        Source::Heuristic => 10,
        Source::Daemon => 5,
    }
}

const fn needs_you_kind_rank(kind: NeedsYouKind) -> u8 {
    match kind {
        NeedsYouKind::Auth => 3,
        NeedsYouKind::Permission => 2,
        NeedsYouKind::Question => 1,
    }
}

/// Claim submitted by an adapter or runtime check into [`StateEngine`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClaimInput {
    /// Signal source.
    pub source: Source,
    /// Claimed state name.
    pub state: StateName,
    /// Sub-kind when `state == NeedsYou`.
    pub needs_you_kind: Option<NeedsYouKind>,
    /// Sub-kind when `state == Error`.
    pub error_kind: Option<ErrorKind>,
    /// Optional detail label (e.g. `"Bash"`, `"background tasks: 1"`).
    pub detail: Option<String>,
    /// Pending approval lock identifier (`apr_...`) when answerable in Switchbay inbox.
    pub lock: Option<String>,
    /// Exit code when `state == Exited`.
    pub exit_code: Option<i32>,
}

/// Resolution outcomes when clearing a pending approval lock (`06 §4.4`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalOutcome {
    /// Approved once.
    Allowed,
    /// Approved for remainder of session.
    AllowedSession,
    /// Denied without interrupting the turn.
    Denied,
    /// Denied and turn interrupted.
    CancelledTurn,
    /// Native prompt timeout / fallback.
    TimeoutNative,
    /// Answered natively in pane (`serverRequest/resolved`, `PostToolUse`, `PermissionDenied`).
    AnsweredInPane,
    /// Withdrawn before response.
    Withdrawn,
    /// Agent connection closed before answer.
    Expired,
}

/// Discrete event fed to [`StateEngine::apply`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StateEvent {
    /// New process / run started (`t`).
    RunStarted { at: i64 },
    /// Structured or hint signal claim.
    Claim { at: i64, claim: ClaimInput },
    /// Switchbay or pane resolved a locked approval.
    ApprovalResolved {
        at: i64,
        lock: String,
        source: Source,
        outcome: ApprovalOutcome,
    },
    /// User sent input in the pane.
    UserInput { at: i64 },
    /// User viewed/acknowledged the session chip.
    MarkSeen { at: i64 },
    /// Raw terminal byte output activity (refreshes inactivity/heuristic staleness).
    Activity { at: i64 },
    /// Window focus state updated (`true` while session pane is focused).
    Focus { at: i64, focused: bool },
    /// Periodic timer tick (`now`).
    Tick { at: i64 },
    /// Direct child process exited (`06 §4.1`).
    Exited { at: i64, code: i32 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct StoredClaim {
    source: Source,
    state: StateName,
    needs_you_kind: Option<NeedsYouKind>,
    error_kind: Option<ErrorKind>,
    detail: Option<String>,
    lock: Option<String>,
    at: i64,
    expires_at: Option<i64>,
    demoted: bool,
}

/// Recorded state transition for provenance/testing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StateTransitionRecord {
    /// Epoch/sim timestamp in ms.
    pub at: i64,
    /// Prior state.
    pub from: StateName,
    /// New state.
    pub to: StateName,
    /// Winning source of the new state.
    pub source: Source,
    /// Reason tag (`claim`, `override`, `lock`, `unlock`, `timeout`, `seen`, `exit`).
    pub reason: String,
}

/// Snapshot of resolved session state returned by [`StateEngine`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolveResult {
    /// Effective state.
    pub state: StateName,
    /// Effective `NeedsYou` sub-kind, if any.
    pub needs_you_kind: Option<NeedsYouKind>,
    /// Effective `Error` sub-kind, if any.
    pub error_kind: Option<ErrorKind>,
    /// Winning signal source.
    pub source: Source,
    /// Optional display detail.
    pub detail: Option<String>,
    /// Whether the state is currently pinned by a pending approval lock.
    pub locked: bool,
    /// Whether the user has seen the terminal state (`Done`/`Error` vs unseen).
    pub seen: bool,
    /// Whether UI should render the `stale` indicator (`>= 120 s` without new claim).
    pub stale: bool,
}

/// Deterministic per-session state resolver implementing `docs/06-state-machine.md`.
#[derive(Debug, Clone)]
pub struct StateEngine {
    cfg: StateConfig,
    run_started_at: Option<i64>,
    exited: Option<(i64, i32)>,
    claims: BTreeMap<Source, StoredClaim>,
    locks: BTreeSet<String>,
    parallel_claims: BTreeMap<String, StoredClaim>,
    last_activity_at: Option<i64>,
    focused: bool,
    seen_after_last_change: bool,
    effective: Option<ResolveResult>,
    transitions: Vec<StateTransitionRecord>,
}

impl Default for StateEngine {
    fn default() -> Self {
        Self::new(StateConfig::default())
    }
}

impl StateEngine {
    /// Creates an engine with `cfg`.
    #[must_use]
    pub fn new(cfg: StateConfig) -> Self {
        Self {
            cfg,
            run_started_at: None,
            exited: None,
            claims: BTreeMap::new(),
            locks: BTreeSet::new(),
            parallel_claims: BTreeMap::new(),
            last_activity_at: None,
            focused: false,
            seen_after_last_change: false,
            effective: None,
            transitions: Vec::new(),
        }
    }

    /// Returns all effective state transitions recorded for the current run.
    #[must_use]
    pub fn transitions(&self) -> &[StateTransitionRecord] {
        &self.transitions
    }

    /// Returns the most recently resolved effective state.
    #[must_use]
    pub fn current(&self) -> Option<&ResolveResult> {
        self.effective.as_ref()
    }

    /// Applies one discrete event at timestamp `at` and resolves effective state.
    pub fn apply(&mut self, event: StateEvent) -> ResolveResult {
        match event {
            StateEvent::RunStarted { at } => {
                self.run_started_at = Some(at);
                self.exited = None;
                self.claims.clear();
                self.locks.clear();
                self.parallel_claims.clear();
                self.last_activity_at = Some(at);
                self.seen_after_last_change = false;
                self.resolve_and_record(at, "claim")
            }
            StateEvent::Exited { at, code } => {
                if self.exited.is_none() {
                    self.exited = Some((at, code));
                    self.locks.clear();
                    self.parallel_claims.clear();
                }
                self.resolve_and_record(at, "exit")
            }
            StateEvent::Focus { at, focused } => {
                self.focused = focused;
                if focused {
                    self.seen_after_last_change = true;
                }
                self.resolve_and_record(at, "seen")
            }
            StateEvent::UserInput { at } | StateEvent::MarkSeen { at } => {
                if self.exited.is_some() {
                    return self.resolve_and_record(at, "exit");
                }
                self.seen_after_last_change = true;
                self.last_activity_at = Some(self.last_activity_at.map_or(at, |prev| prev.max(at)));
                if let Some(cur) = &self.effective
                    && cur.state == StateName::Done
                {
                    self.claims.insert(
                        Source::User,
                        StoredClaim {
                            source: Source::User,
                            state: StateName::Idle,
                            needs_you_kind: None,
                            error_kind: None,
                            detail: None,
                            lock: None,
                            at,
                            expires_at: None,
                            demoted: false,
                        },
                    );
                }
                self.resolve_and_record(at, "seen")
            }
            StateEvent::Activity { at } => {
                self.last_activity_at = Some(self.last_activity_at.map_or(at, |prev| prev.max(at)));
                if let Some(h) = self.claims.get_mut(&Source::Heuristic)
                    && h.state == StateName::Working
                {
                    let ttl = i64::try_from(self.cfg.heuristic_working_ttl_ms).unwrap_or(1500);
                    h.expires_at = Some(at + ttl);
                    h.at = at;
                }
                self.resolve_and_record(at, "claim")
            }
            StateEvent::Tick { at } => self.resolve_and_record(at, "timeout"),
            StateEvent::Claim { at, claim } => {
                if self.exited.is_some() {
                    return self.resolve_and_record(at, "exit");
                }
                if claim.state == StateName::Exited {
                    self.exited = Some((at, claim.exit_code.unwrap_or(0)));
                    self.locks.clear();
                    return self.resolve_and_record(at, "exit");
                }
                self.ingest_claim(at, claim);
                self.resolve_and_record(at, "claim")
            }
            StateEvent::ApprovalResolved {
                at,
                lock,
                source,
                outcome,
            } => {
                if self.exited.is_some() {
                    return self.resolve_and_record(at, "exit");
                }
                self.locks.remove(&lock);
                self.parallel_claims.remove(&lock);
                self.apply_approval_outcome(at, &lock, source, outcome);
                self.resolve_and_record(at, "unlock")
            }
        }
    }

    fn ingest_claim(&mut self, at: i64, claim: ClaimInput) {
        if let Some(ref lock_id) = claim.lock {
            self.locks.insert(lock_id.clone());
        }
        let expires_at = match claim.source {
            Source::Osc9 | Source::Osc777 | Source::Bell => {
                let ttl_ms = i64::try_from(self.cfg.hint_ttl_s * 1000).unwrap_or(30_000);
                Some(at + ttl_ms)
            }
            Source::StatusCmd
                if claim.needs_you_kind == Some(NeedsYouKind::Question)
                    && claim.detail.as_deref() == Some("review pending") =>
            {
                let ttl_ms = i64::try_from(self.cfg.hint_ttl_s * 1000).unwrap_or(30_000);
                Some(at + ttl_ms)
            }
            Source::Heuristic if claim.state == StateName::Working => {
                let ttl_ms = i64::try_from(self.cfg.heuristic_working_ttl_ms).unwrap_or(1500);
                Some(at + ttl_ms)
            }
            _ => None,
        };

        // Any higher-or-equal claim clears older `User` `Idle` marker when a new turn begins.
        if claim.state == StateName::Working {
            self.seen_after_last_change = false;
            self.last_activity_at = Some(self.last_activity_at.map_or(at, |p| p.max(at)));
            self.claims.remove(&Source::User);
            self.claims.remove(&Source::Daemon);
        } else if claim.state == StateName::Done || claim.state == StateName::Error {
            self.seen_after_last_change = self.focused;
        }

        // A status update can replace the source's latest claim while several separate
        // permission requests are still pending. Keep each request until it resolves.
        if let Some(prev) = self.claims.get(&claim.source)
            && let Some(ref old_lock) = prev.lock
            && claim.lock.as_ref() != Some(old_lock)
        {
            self.parallel_claims.insert(old_lock.clone(), prev.clone());
        }

        // Clear any prior User Idle marker if a newer non-hint Idle/NeedsYou arrives from another source.
        if source_priority(claim.source) >= 50 && claim.state != StateName::Idle {
            self.claims.remove(&Source::User);
        }
        // Any real claim >= Heuristic supersedes a Daemon prediction (`V39` -> `V40`).
        if source_priority(claim.source) >= 10 {
            self.claims.remove(&Source::Daemon);
        }

        self.claims.insert(
            claim.source,
            StoredClaim {
                source: claim.source,
                state: claim.state,
                needs_you_kind: claim.needs_you_kind,
                error_kind: claim.error_kind,
                detail: claim.detail,
                lock: claim.lock,
                at,
                expires_at,
                demoted: false,
            },
        );
    }

    fn apply_approval_outcome(
        &mut self,
        at: i64,
        lock: &str,
        source: Source,
        outcome: ApprovalOutcome,
    ) {
        let synthetic_state = match outcome {
            ApprovalOutcome::Allowed
            | ApprovalOutcome::AllowedSession
            | ApprovalOutcome::Denied => Some(StateName::Working),
            ApprovalOutcome::CancelledTurn => Some(StateName::Idle),
            ApprovalOutcome::TimeoutNative
            | ApprovalOutcome::AnsweredInPane
            | ApprovalOutcome::Withdrawn
            | ApprovalOutcome::Expired => None,
        };

        if let Some(new_state) = synthetic_state {
            if let Some(current) = self.claims.get(&source)
                && let Some(other_lock) = current.lock.as_ref().filter(|l| l.as_str() != lock)
            {
                self.parallel_claims
                    .insert(other_lock.clone(), current.clone());
            }
            self.claims.insert(
                source,
                StoredClaim {
                    source,
                    state: new_state,
                    needs_you_kind: None,
                    error_kind: None,
                    detail: None,
                    lock: None,
                    at,
                    expires_at: None,
                    demoted: false,
                },
            );
            return;
        }

        for claim in self.claims.values_mut() {
            if claim.lock.as_deref() == Some(lock) {
                claim.lock = None;
                claim.demoted = true;
                if outcome == ApprovalOutcome::Expired {
                    claim.expires_at = Some(at);
                }
            }
        }
    }

    fn resolve_at(&self, now: i64) -> ResolveResult {
        if let Some((_exit_at, _code)) = self.exited {
            return ResolveResult {
                state: StateName::Exited,
                needs_you_kind: None,
                error_kind: None,
                source: Source::Process,
                detail: None,
                locked: false,
                seen: true,
                stale: false,
            };
        }

        let live: Vec<&StoredClaim> = self
            .claims
            .values()
            .chain(self.parallel_claims.values())
            .filter(|c| c.expires_at.is_none_or(|exp| now < exp))
            .collect();

        if live.is_empty() {
            let start_ms = self.run_started_at.unwrap_or(0);
            let start_timeout_ms =
                i64::try_from(self.cfg.starting_timeout_s * 1000).unwrap_or(20_000);
            if now - start_ms < start_timeout_ms {
                return ResolveResult {
                    state: StateName::Starting,
                    needs_you_kind: None,
                    error_kind: None,
                    source: Source::Process,
                    detail: None,
                    locked: false,
                    seen: true,
                    stale: false,
                };
            }
            return ResolveResult {
                state: StateName::Unknown,
                needs_you_kind: None,
                error_kind: None,
                source: Source::Daemon,
                detail: Some("no status signal yet".to_string()),
                locked: false,
                seen: true,
                stale: false,
            };
        }

        let (best, locked) = self.select_winning_claim(&live);

        let mut state = best.state;
        let mut seen = true;

        // `06 §4.5`: seen handling on `Done` and `Error`.
        if state == StateName::Done {
            if self.seen_after_last_change {
                state = StateName::Idle;
                seen = true;
            } else {
                seen = false;
            }
        } else if state == StateName::Error {
            seen = self.seen_after_last_change;
        }

        // `06 §6`: Working -> Unknown if no claim and no output activity for `working_unknown_after_s`.
        let last_act = self.last_activity_at.unwrap_or(best.at).max(best.at);
        let working_unknown_ms =
            i64::try_from(self.cfg.working_unknown_after_s * 1000).unwrap_or(600_000);
        if state == StateName::Working && (now - last_act) > working_unknown_ms {
            return ResolveResult {
                state: StateName::Unknown,
                needs_you_kind: None,
                error_kind: None,
                source: Source::Daemon,
                detail: Some("no signal for 10 min".to_string()),
                locked: false,
                seen: true,
                stale: false,
            };
        }

        let stale_ms = i64::try_from(self.cfg.stale_badge_after_s * 1000).unwrap_or(120_000);
        let is_stale = !locked && (now - best.at) >= stale_ms && state == StateName::Working;

        ResolveResult {
            state,
            needs_you_kind: if state == StateName::NeedsYou {
                best.needs_you_kind
            } else {
                None
            },
            error_kind: if state == StateName::Error {
                best.error_kind
            } else {
                None
            },
            source: best.source,
            detail: best.detail.clone(),
            locked,
            seen,
            stale: is_stale,
        }
    }

    fn select_winning_claim<'a>(&self, live: &[&'a StoredClaim]) -> (&'a StoredClaim, bool) {
        let priority = |c: &StoredClaim| {
            if c.source == Source::StatusCmd
                && c.needs_you_kind == Some(NeedsYouKind::Question)
                && c.detail.as_deref() == Some("review pending")
            {
                source_priority(Source::Osc9)
            } else {
                source_priority(c.source)
            }
        };
        let pool: Vec<&StoredClaim> = {
            let non_demoted: Vec<&StoredClaim> =
                live.iter().copied().filter(|c| !c.demoted).collect();
            if non_demoted.is_empty() {
                live.to_vec()
            } else {
                non_demoted
            }
        };

        let mut best = *pool
            .iter()
            .max_by_key(|c| (priority(c), c.at))
            .expect("pool non-empty");

        // `06 §4.2`: newer lower-priority override (source prio >= 50, at > best.at + grace, unlocked).
        let mut by_time_desc = pool;
        by_time_desc.sort_by_key(|a| std::cmp::Reverse(a.at));
        for c in by_time_desc {
            let prio = priority(c);
            let best_prio = priority(best);
            if prio >= 50
                && prio < best_prio
                && c.at > best.at + self.cfg.override_grace_ms
                && best.lock.is_none()
            {
                best = c;
                break;
            }
        }

        // `06 §4.3`: pending approval locks keep `NeedsYou`.
        let mut locked = best.lock.as_ref().is_some_and(|l| self.locks.contains(l));
        if !self.locks.is_empty() && best.state != StateName::NeedsYou {
            let newest_locked = live
                .iter()
                .copied()
                .filter(|c| c.lock.as_ref().is_some_and(|l| self.locks.contains(l)))
                .max_by_key(|c| c.at);
            if let Some(lc) = newest_locked {
                best = lc;
                locked = true;
            }
        }

        // `06 §4.6`: NeedsYou kind precedence `auth > permission > question` among live NeedsYou claims
        // (hints `< 50` never override a higher-priority source per `06 §4.2` and `V32`).
        if best.state == StateName::NeedsYou {
            let best_prio = priority(best);
            let best_needs = live
                .iter()
                .copied()
                .filter(|c| {
                    c.state == StateName::NeedsYou
                        && (!c.demoted || c.lock.is_some())
                        && (priority(c) >= 50 || priority(c) >= best_prio)
                })
                .max_by_key(|c| {
                    let kind_rank = c.needs_you_kind.map_or(0, needs_you_kind_rank);
                    (kind_rank, priority(c), c.at)
                });
            if let Some(winner) = best_needs
                && winner.needs_you_kind.map_or(0, needs_you_kind_rank)
                    > best.needs_you_kind.map_or(0, needs_you_kind_rank)
            {
                best = winner;
            }
        }

        (best, locked)
    }

    fn resolve_and_record(&mut self, at: i64, reason: &str) -> ResolveResult {
        let resolved = self.resolve_at(at);
        let prev_state = self.effective.as_ref().map(|e| e.state);
        if prev_state != Some(resolved.state) {
            let from = prev_state.unwrap_or(resolved.state);
            let final_reason = if prev_state.is_some()
                && reason == "claim"
                && self
                    .effective
                    .as_ref()
                    .is_some_and(|e| source_priority(e.source) > source_priority(resolved.source))
            {
                "override".to_string()
            } else if resolved.locked {
                "lock".to_string()
            } else {
                reason.to_string()
            };
            self.transitions.push(StateTransitionRecord {
                at,
                from,
                to: resolved.state,
                source: resolved.source,
                reason: final_reason,
            });
        }
        self.effective = Some(resolved.clone());
        resolved
    }
}

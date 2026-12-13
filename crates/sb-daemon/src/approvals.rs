//! Approval lifetimes and the single gesture-authorized Claude decision boundary.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use sb_adapters::claude::ApprovalPreview;
use sb_adapters::codex::approvals::Choice;
use sb_ipc::pipe::ConnectionHandle;
use sb_protocol::{
    AgentId, Approval, ApprovalChannel, ApprovalHistoryParams, ApprovalKind, ApprovalOption,
    ApprovalResolvedBy, ApprovalRespondParams, ApprovalStatus, JsonRpcError, RpcErrorKind, Source,
    TimelineEventKind,
};
use sb_state::ApprovalOutcome;
use sb_store::{Store, WriteOp, redact::Redactor};
use serde_json::{Value, json};
use tokio::{sync::oneshot, time::Instant};

use crate::session::{codex_server::Offer, ids::new_ulid, manager::now_ms};
use crate::timeline::{NewTimelineEvent, append_timeline_event};

const NATIVE_CARD_MS: i64 = 600_000;

type Reply = oneshot::Sender<Vec<u8>>;

pub(crate) struct CodexDecision {
    choice: Choice,
    conn: ConnectionHandle,
    deadline: Instant,
}

impl CodexDecision {
    pub fn choice(&self) -> Option<Choice> {
        (self.conn.is_ui() && Instant::now() < self.deadline).then_some(self.choice)
    }
}

struct CodexHold {
    offer: Offer,
    deadline: Instant,
}

pub(crate) struct HookDelivery {
    pub event: sb_hookd::HookEvent,
    pub held: Option<(Reply, Instant, Duration, bool)>,
}

struct Held {
    reply: Option<Reply>,
    deadline: Instant,
    received: Instant,
    tool_hash: u64,
    suggestions: Vec<Value>,
    tool: String,
    sequential: bool,
    dialog_last_seen: Option<Instant>,
}

impl Held {
    fn terminal_at(&self, now: Instant) -> Option<ApprovalStatus> {
        if now >= self.deadline {
            Some(ApprovalStatus::TimeoutNative)
        } else if self.reply.as_ref().is_none_or(Reply::is_closed) {
            Some(ApprovalStatus::Withdrawn)
        } else {
            None
        }
    }

    fn release(&mut self) {
        if let Some(reply) = self.reply.take() {
            let _ = reply.send(Vec::new());
        }
    }

    // The only outbound frame containing an authorization. The response handler below
    // checks the authenticated connection, user gesture, live channel, and offered option.
    fn encode_decision(&self, p: &ApprovalRespondParams) -> Option<Decision> {
        use ApprovalOption::{
            AllowOnce, AllowSession, AnswerInPane, CancelTurn, Deny, DenyWithMessage,
        };
        #[derive(serde::Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Envelope {
            hook_specific_output: HookOutput,
        }
        #[derive(serde::Serialize)]
        #[serde(rename_all = "camelCase")]
        struct HookOutput {
            hook_event_name: &'static str,
            decision: ClaudeDecision,
        }
        #[derive(serde::Serialize)]
        #[serde(rename_all = "camelCase")]
        struct ClaudeDecision {
            behavior: &'static str,
            #[serde(skip_serializing_if = "Option::is_none")]
            updated_permissions: Option<[Value; 1]>,
            #[serde(skip_serializing_if = "Option::is_none")]
            message: Option<String>,
            #[serde(skip_serializing_if = "Option::is_none")]
            interrupt: Option<bool>,
        }
        let mut decision = ClaudeDecision {
            behavior: "deny",
            updated_permissions: None,
            message: None,
            interrupt: None,
        };
        let status = match p.option {
            AllowOnce | AllowSession => {
                decision.behavior = "allow";
                if p.option == AllowSession {
                    let rule = session_rule(
                        &self.tool,
                        &self.suggestions,
                        p.suggestion_index
                            .and_then(|index| usize::try_from(index).ok()),
                    )?;
                    decision.updated_permissions = Some([rule]);
                    ApprovalStatus::AllowedSession
                } else {
                    ApprovalStatus::Allowed
                }
            }
            Deny => ApprovalStatus::Denied,
            DenyWithMessage => {
                decision.message.clone_from(&p.message);
                ApprovalStatus::Denied
            }
            CancelTurn => {
                decision.message = Some("Cancelled from Switchbay".into());
                decision.interrupt = Some(true);
                ApprovalStatus::CancelledTurn
            }
            AnswerInPane => {
                return Some(Decision {
                    status: ApprovalStatus::AnsweredInPane,
                    body: Vec::new(),
                });
            }
        };
        Some(Decision {
            status,
            body: serde_json::to_vec(&Envelope {
                hook_specific_output: HookOutput {
                    hook_event_name: "PermissionRequest",
                    decision,
                },
            })
            .ok()?,
        })
    }
}

struct Decision {
    status: ApprovalStatus,
    body: Vec<u8>,
}

fn session_rule(tool: &str, suggestions: &[Value], index: Option<usize>) -> Option<Value> {
    let allowed = |value: &Value| value["type"] == "addRules" && value["behavior"] == "allow";
    let suggestion = match index {
        Some(index) => suggestions.get(index).filter(|v| allowed(v))?,
        None => {
            if let Some(suggestion) = suggestions.iter().find(|v| allowed(v)) {
                suggestion
            } else {
                return matches!(tool, "Edit" | "Write" | "MultiEdit" | "NotebookEdit").then(
                    || json!({"type":"setMode", "mode":"acceptEdits", "destination":"session"}),
                );
            }
        }
    };
    let rules: Vec<_> = suggestion["rules"]
        .as_array()?
        .iter()
        .filter_map(|rule| {
            let name = rule["toolName"].as_str().filter(|name| !name.is_empty())?;
            let mut copy = json!({"toolName":name});
            if !tool.starts_with("mcp__")
                && let Some(content) = rule["ruleContent"].as_str()
            {
                copy["ruleContent"] = json!(content);
            }
            Some(copy)
        })
        .collect();
    (!rules.is_empty()).then(
        || json!({"type":"addRules", "behavior":"allow", "destination":"session", "rules":rules}),
    )
}

fn fingerprint(payload: &Value) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hash = DefaultHasher::new();
    payload["tool_name"].as_str().hash(&mut hash);
    payload["tool_input"].to_string().hash(&mut hash);
    hash.finish()
}

struct Card {
    view: Approval,
    run_id: String,
    held: Option<Held>,
    codex: Option<CodexHold>,
    source: Source,
    session_rule_hash: Option<u64>,
    allowed_tool_hash: Option<u64>,
    codex_key: Option<(String, i64)>,
}

pub(crate) struct Resolution {
    pub id: String,
    pub source: Source,
    pub outcome: ApprovalOutcome,
}

#[derive(Default)]
#[allow(clippy::struct_field_names)]
struct Cards {
    cards: BTreeMap<String, Card>,
    subscribers: HashMap<u64, ConnectionHandle>,
    resolved: HashMap<String, Vec<Resolution>>,
    concurrent_negative: HashMap<String, String>,
    concurrent_sampled: HashSet<String>,
}

pub(crate) struct Broker {
    state: Mutex<Cards>,
    store: Arc<Store>,
    redactor: Redactor,
    hold_without_ui: bool,
}

impl Broker {
    pub fn new(store: Arc<Store>, patterns: &[String], hold_without_ui: bool) -> Self {
        let _ = store
            .writer()
            .try_send(WriteOp::ExpireApprovals { at: now_ms() });
        Self {
            state: Mutex::new(Cards::default()),
            store,
            redactor: Redactor::new(patterns).unwrap_or_default(),
            hold_without_ui,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Cards> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn subscribe(&self, conn: &ConnectionHandle, active: bool) {
        let mut state = self.lock();
        if active {
            state.subscribers.insert(conn.id(), conn.clone());
        } else if state.subscribers.remove(&conn.id()).is_some() && !has_ui(&state) {
            self.release_matching(
                &mut state,
                |card| card.held.is_some() || card.codex.is_some(),
                ApprovalStatus::TimeoutNative,
                ApprovalResolvedBy::Daemon,
                "ui_disconnected",
            );
        }
    }

    #[allow(clippy::too_many_arguments, clippy::needless_pass_by_value)]
    pub fn claude(
        &self,
        session: &str,
        run_id: &str,
        payload: &Value,
        preview: ApprovalPreview,
        reply: Reply,
        deadline: Instant,
        hold_duration: Duration,
        sequential: bool,
        session_rules: bool,
    ) -> (Option<String>, bool) {
        let mut state = self.lock();
        let now = Instant::now();
        let at = now_ms();
        let hash = fingerprint(payload);
        let ineffective = state.cards.values_mut().any(|card| {
            card.run_id == run_id
                && card.session_rule_hash == Some(hash)
                && card.session_rule_hash.take().is_some()
        });
        let raw_tool = payload["tool_name"].as_str().unwrap_or("Tool");
        let suggestions = payload["permission_suggestions"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let mut options = vec![ApprovalOption::AllowOnce];
        if session_rules && !ineffective && session_rule(raw_tool, &suggestions, None).is_some() {
            options.push(ApprovalOption::AllowSession);
        }
        options.extend([
            ApprovalOption::Deny,
            ApprovalOption::DenyWithMessage,
            ApprovalOption::CancelTurn,
            ApprovalOption::AnswerInPane,
        ]);
        let id = format!("apr_{}", new_ulid());
        let input = self.display_value(&payload["tool_input"], 65_536);
        let card = Card {
            view: Approval {
                approval_id: id.clone(),
                session_id: session.into(),
                agent: AgentId::Claude,
                channel: ApprovalChannel::ClaudeHook,
                kind: match raw_tool {
                    "Bash" => ApprovalKind::Command,
                    "Write" | "Edit" | "MultiEdit" | "NotebookEdit" => ApprovalKind::FileChange,
                    tool if tool.starts_with("mcp__") => ApprovalKind::McpTool,
                    _ => ApprovalKind::Tool,
                },
                tool_name: Some(self.redactor.redact(&preview.tool)),
                input: Some(input),
                cwd: payload["cwd"]
                    .as_str()
                    .map(|s| self.redactor.redact_truncated(s, 1024)),
                reason: Some(self.redactor.redact(&preview.summary)),
                suggestions: (!suggestions.is_empty()).then(|| {
                    suggestions
                        .iter()
                        .map(|value| self.display_value(value, 4096))
                        .collect()
                }),
                options,
                status: ApprovalStatus::Pending,
                created_at: at,
                expires_at: Some(
                    at.saturating_add(
                        i64::try_from(deadline.saturating_duration_since(now).as_millis())
                            .unwrap_or(i64::MAX),
                    ),
                ),
                resolved_at: None,
                resolved_by: None,
                message: None,
            },
            run_id: run_id.into(),
            held: Some(Held {
                reply: Some(reply),
                deadline,
                received: deadline - hold_duration,
                tool_hash: hash,
                suggestions,
                tool: raw_tool.into(),
                sequential,
                dialog_last_seen: None,
            }),
            codex: None,
            source: Source::Hook,
            session_rule_hash: None,
            allowed_tool_hash: None,
            codex_key: None,
        };
        self.save(&card, None, "hook", &["created"]);
        if !has_ui(&state) && !self.hold_without_ui {
            self.resolve(
                &mut state,
                card,
                ApprovalStatus::TimeoutNative,
                ApprovalResolvedBy::Daemon,
                None,
                "no_ui",
                &["timeout"],
            );
            return (None, ineffective);
        }
        notify(&state, "approval.created", &card.view);
        state.cards.insert(id.clone(), card);
        (Some(id), ineffective)
    }

    pub fn codex(
        &self,
        session: &str,
        run: &str,
        offer: Offer,
        timeout: Duration,
    ) -> Option<String> {
        let mut state = self.lock();
        if !has_ui(&state) && !self.hold_without_ui {
            offer.withdraw();
            return None;
        }
        let request = &offer.request;
        let mut options = vec![ApprovalOption::AllowOnce];
        if request.session_allowed {
            options.push(ApprovalOption::AllowSession);
        }
        options.extend([
            ApprovalOption::Deny,
            ApprovalOption::CancelTurn,
            ApprovalOption::AnswerInPane,
        ]);
        let now = now_ms();
        let id = format!("apr_{}", new_ulid());
        let card = Card {
            view: Approval {
                approval_id: id.clone(),
                session_id: session.into(),
                agent: AgentId::Codex,
                channel: ApprovalChannel::CodexAppServer,
                kind: request.kind,
                tool_name: None,
                input: Some(self.display_value(&request.input, 65_536)),
                cwd: request
                    .cwd
                    .as_ref()
                    .map(|s| self.redactor.redact_truncated(s, 1024)),
                reason: request
                    .reason
                    .as_ref()
                    .map(|s| self.redactor.redact_truncated(s, 1000)),
                suggestions: None,
                options,
                status: ApprovalStatus::Pending,
                created_at: now,
                expires_at: Some(
                    now.saturating_add(i64::try_from(timeout.as_millis()).unwrap_or(i64::MAX)),
                ),
                resolved_at: None,
                resolved_by: None,
                message: None,
            },
            run_id: run.into(),
            held: None,
            codex_key: Some((request.thread.clone(), request.id)),
            codex: Some(CodexHold {
                offer,
                deadline: Instant::now() + timeout,
            }),
            source: Source::AppServer,
            session_rule_hash: None,
            allowed_tool_hash: None,
        };
        self.save(&card, None, "app_server", &["created"]);
        notify(&state, "approval.created", &card.view);
        state.cards.insert(id.clone(), card);
        Some(id)
    }

    pub fn codex_resolved(&self, run: &str, thread: &str, id: i64) {
        self.release_matching(
            &mut self.lock(),
            |card| {
                card.run_id == run
                    && card.codex.as_ref().is_some_and(|hold| {
                        hold.offer.request.thread == thread && hold.offer.request.id == id
                    })
            },
            ApprovalStatus::AnsweredInPane,
            ApprovalResolvedBy::Pane,
            "server_resolved",
        );
    }

    pub fn codex_written(&self, run: &str, thread: &str, id: i64) {
        let state = self.lock();
        if let Some(card) = state.cards.values().find(|card| {
            card.run_id == run
                && card
                    .codex_key
                    .as_ref()
                    .is_some_and(|(t, i)| t == thread && *i == id)
        }) {
            self.audit(card, None, "sent", &["channel_written"]);
        }
    }

    pub fn codex_unconfirmed(&self, run: &str, thread: &str, id: i64) {
        let state = self.lock();
        if let Some(card) = state.cards.values().find(|card| {
            card.run_id == run
                && card
                    .codex_key
                    .as_ref()
                    .is_some_and(|(t, i)| t == thread && *i == id)
        }) {
            self.audit(card, None, "unconfirmed", &["channel_failed"]);
        }
    }

    pub fn codex_unavailable(&self, run: &str) {
        self.release_matching(
            &mut self.lock(),
            |card| card.run_id == run && card.codex.is_some(),
            ApprovalStatus::TimeoutNative,
            ApprovalResolvedBy::Daemon,
            "app_server_unavailable",
        );
    }

    fn display_value(&self, value: &Value, max: usize) -> Value {
        // Redact string leaves before JSON escaping. Newlines in private keys can be significant.
        fn redact(redactor: &Redactor, value: &Value) -> Value {
            match value {
                Value::String(text) => Value::String(redactor.redact(text)),
                Value::Array(values) => {
                    Value::Array(values.iter().map(|v| redact(redactor, v)).collect())
                }
                Value::Object(fields) => Value::Object(
                    fields
                        .iter()
                        .map(|(k, v)| {
                            let field = k.to_ascii_lowercase();
                            let sensitive = [
                                "password",
                                "passwd",
                                "token",
                                "secret",
                                "api_key",
                                "apikey",
                                "private_key",
                                "authorization",
                                "email",
                            ]
                            .iter()
                            .any(|part| field.contains(part));
                            (
                                redactor.redact(k),
                                if sensitive {
                                    json!("«redacted»")
                                } else {
                                    redact(redactor, v)
                                },
                            )
                        })
                        .collect(),
                ),
                value => value.clone(),
            }
        }
        let cleaned = redact(&self.redactor, value);
        let encoded = cleaned.to_string();
        if encoded.len() <= max {
            cleaned
        } else {
            let mut end = max.saturating_sub(4);
            while !encoded.is_char_boundary(end) {
                end -= 1;
            }
            json!(format!("{}…", &encoded[..end]))
        }
    }

    pub fn alert(
        &self,
        session: &str,
        run: &str,
        agent: AgentId,
        source: Source,
        kind: ApprovalKind,
        reason: Option<&str>,
    ) {
        let mut state = self.lock();
        // Only a pending alert suppresses a new one: resolved cards stay in `cards`, and
        // matching them dropped every later prompt in the run (VT-16).
        if state.cards.values().any(|card| {
            card.run_id == run
                && card.view.channel == ApprovalChannel::AlertOnly
                && card.view.status == ApprovalStatus::Pending
        }) {
            return;
        }
        let id = format!("apr_{}", new_ulid());
        let card = Card {
            run_id: run.into(),
            held: None,
            codex: None,
            source,
            session_rule_hash: None,
            allowed_tool_hash: None,
            codex_key: None,
            view: Approval {
                approval_id: id.clone(),
                session_id: session.into(),
                agent,
                channel: ApprovalChannel::AlertOnly,
                kind,
                tool_name: None,
                input: None,
                cwd: None,
                reason: reason.map(|text| self.redactor.redact_truncated(text, 1000)),
                suggestions: None,
                options: vec![ApprovalOption::AnswerInPane],
                status: ApprovalStatus::Pending,
                created_at: now_ms(),
                expires_at: None,
                resolved_at: None,
                resolved_by: None,
                message: None,
            },
        };
        self.save(&card, None, "alert", &["created"]);
        notify(&state, "approval.created", &card.view);
        state.cards.insert(id, card);
    }

    pub fn focus(&self, session: &str) -> bool {
        let mut state = self.lock();
        self.release_matching(
            &mut state,
            |card| {
                card.view.session_id == session
                    && card.held.as_ref().is_some_and(|hold| hold.sequential)
            },
            ApprovalStatus::TimeoutNative,
            ApprovalResolvedBy::Pane,
            "released_focus",
        )
    }

    pub fn native_hook(&self, run: &str, event: &str, payload: &Value) {
        let mut state = self.lock();
        let tool_hash = fingerprint(payload);
        if matches!(event, "PostToolUse" | "PostToolUseFailure") {
            for card in state.cards.values_mut().filter(|card| card.run_id == run) {
                if card.session_rule_hash == Some(tool_hash) {
                    card.session_rule_hash = None;
                }
            }
        }
        if event == "PermissionDenied" {
            for card in state.cards.values_mut().filter(|card| card.run_id == run) {
                if card.allowed_tool_hash == Some(tool_hash) {
                    card.allowed_tool_hash = None;
                    self.save(card, None, "native_denial_after_allow", &["conflict"]);
                }
            }
        }
        self.release_matching(
            &mut state,
            |card| {
                card.run_id == run
                    && card.held.as_ref().is_some_and(|hold| match event {
                        "PostToolUse" | "PostToolUseFailure" => hold.tool_hash == tool_hash,
                        "PermissionDenied" | "UserPromptSubmit" | "Stop" => true,
                        _ => false,
                    })
            },
            ApprovalStatus::AnsweredInPane,
            ApprovalResolvedBy::Pane,
            "native_hook",
        );
    }

    pub fn working(&self, run: &str) {
        let now = Instant::now();
        self.release_matching(
            &mut self.lock(),
            |card| {
                card.run_id == run
                    && card.held.as_ref().is_some_and(|hold| {
                        now.saturating_duration_since(hold.received) > Duration::from_secs(2)
                    })
            },
            ApprovalStatus::AnsweredInPane,
            ApprovalResolvedBy::Pane,
            "working_signal",
        );
    }

    pub fn native_dialog_sample(
        &self,
        run: &str,
        version: &str,
        visible: bool,
        notification: bool,
        last_output_at: Option<i64>,
    ) -> Option<bool> {
        let mut state = self.lock();
        if state.concurrent_sampled.contains(run) {
            return None;
        }
        let now = Instant::now();
        let card = state
            .cards
            .values()
            .find(|card| card.run_id == run && card.held.is_some())?;
        let hold = card.held.as_ref()?;
        let age = now.saturating_duration_since(hold.received);
        if notification
            || (visible && (Duration::from_millis(300)..=Duration::from_secs(3)).contains(&age))
        {
            state.concurrent_sampled.insert(run.to_owned());
            state.concurrent_negative.remove(version);
            return Some(true);
        }
        if age >= Duration::from_secs(3)
            && last_output_at.is_some_and(|at| at > card.view.created_at)
        {
            state.concurrent_sampled.insert(run.to_owned());
            if state
                .concurrent_negative
                .insert(version.to_owned(), run.to_owned())
                .is_some()
            {
                return Some(false);
            }
        }
        None
    }

    pub fn dialog_visibility(&self, run: &str, visible: bool) {
        let mut state = self.lock();
        let now = Instant::now();
        let mut vanished = HashSet::new();
        for (id, card) in state
            .cards
            .iter_mut()
            .filter(|(_, card)| card.run_id == run)
        {
            if let Some(hold) = &mut card.held {
                if visible {
                    hold.dialog_last_seen = Some(now);
                } else if hold
                    .dialog_last_seen
                    .is_some_and(|last| now - last > Duration::from_secs(1))
                {
                    vanished.insert(id.clone());
                }
            }
        }
        self.release_matching(
            &mut state,
            |card| vanished.contains(&card.view.approval_id),
            ApprovalStatus::AnsweredInPane,
            ApprovalResolvedBy::Pane,
            "dialog_disappeared",
        );
    }

    pub fn has_held(&self, run: &str) -> bool {
        self.lock()
            .cards
            .values()
            .any(|card| card.run_id == run && card.held.is_some())
    }

    /// Whether `run` has any pending card.
    pub fn has_pending(&self, run: &str) -> bool {
        self.lock()
            .cards
            .values()
            .any(|card| card.run_id == run && card.view.status == ApprovalStatus::Pending)
    }

    pub fn clear_alert(&self, run: &str) {
        self.release_matching(
            &mut self.lock(),
            |card| card.run_id == run && card.view.channel == ApprovalChannel::AlertOnly,
            ApprovalStatus::AnsweredInPane,
            ApprovalResolvedBy::Pane,
            "state_changed",
        );
    }

    pub fn end_run(&self, run: &str) {
        let mut state = self.lock();
        self.release_matching(
            &mut state,
            |card| card.run_id == run,
            ApprovalStatus::Withdrawn,
            ApprovalResolvedBy::Agent,
            "run_ended",
        );
        state.concurrent_sampled.remove(run);
    }

    fn release_matching(
        &self,
        state: &mut Cards,
        matches: impl Fn(&Card) -> bool,
        status: ApprovalStatus,
        by: ApprovalResolvedBy,
        reason: &'static str,
    ) -> bool {
        let ids: Vec<_> = state
            .cards
            .iter()
            .filter(|(_, card)| card.view.status == ApprovalStatus::Pending && matches(card))
            .map(|(id, _)| id.clone())
            .collect();
        for id in &ids {
            if let Some(card) = state.cards.remove(id) {
                let events: &[_] = if status == ApprovalStatus::TimeoutNative {
                    &["timeout"]
                } else {
                    &["resolved_externally"]
                };
                self.resolve(state, card, status, by, None, reason, events);
            }
        }
        !ids.is_empty()
    }

    pub fn tick(&self) {
        let mut state = self.lock();
        let now = Instant::now();
        for (status, by, reason) in [
            (
                ApprovalStatus::TimeoutNative,
                ApprovalResolvedBy::Timeout,
                "released_timeout",
            ),
            (
                ApprovalStatus::Withdrawn,
                ApprovalResolvedBy::Agent,
                "agent_disconnected",
            ),
        ] {
            self.release_matching(
                &mut state,
                |card| {
                    let codex = card.codex.as_ref().and_then(|hold| {
                        if now >= hold.deadline {
                            Some(ApprovalStatus::TimeoutNative)
                        } else if !hold.offer.is_open() {
                            Some(ApprovalStatus::Withdrawn)
                        } else {
                            None
                        }
                    });
                    card.held
                        .as_ref()
                        .and_then(|hold| hold.terminal_at(now))
                        .or(codex)
                        == Some(status)
                },
                status,
                by,
                reason,
            );
        }
        let at = now_ms();
        state.cards.retain(|_, card| {
            card.view
                .resolved_at
                .is_none_or(|end| at - end < NATIVE_CARD_MS)
        });
    }

    pub fn updates(&self, session: &str) -> (Vec<Resolution>, u32) {
        let mut state = self.lock();
        let count = state
            .cards
            .values()
            .filter(|card| {
                card.view.session_id == session && card.view.status == ApprovalStatus::Pending
            })
            .count();
        (
            state.resolved.remove(session).unwrap_or_default(),
            u32::try_from(count).unwrap_or(u32::MAX),
        )
    }

    pub fn list(&self, session: Option<&str>) -> Vec<Approval> {
        let mut cards: Vec<_> = self
            .lock()
            .cards
            .values()
            .filter(|card| {
                card.view.status == ApprovalStatus::Pending
                    && session.is_none_or(|session| session == card.view.session_id)
            })
            .map(|card| card.view.clone())
            .collect();
        cards.sort_by_key(|card| card.created_at);
        cards
    }

    pub fn history(&self, p: &ApprovalHistoryParams) -> Result<Vec<Approval>, JsonRpcError> {
        let state = self.lock();
        let persisted = self
            .store
            .read_conn()
            .and_then(|conn| sb_store::queries::query_approvals(&conn, p, None))
            .map_err(|_| error(RpcErrorKind::InternalError))?;
        let mut cards: BTreeMap<_, _> = persisted
            .into_iter()
            .map(|card| (card.approval_id.clone(), card))
            .collect();
        cards.extend(
            state
                .cards
                .values()
                .filter(|card| {
                    let view = &card.view;
                    view.status != ApprovalStatus::Pending
                        && p.session_id
                            .as_ref()
                            .is_none_or(|id| id == &view.session_id)
                        && p.before_created_at.is_none_or(|at| view.created_at < at)
                })
                .map(|card| (card.view.approval_id.clone(), card.view.clone())),
        );
        let mut cards: Vec<_> = cards.into_values().collect();
        cards.sort_by(|a, b| {
            b.created_at
                .cmp(&a.created_at)
                .then_with(|| b.approval_id.cmp(&a.approval_id))
        });
        cards.truncate(p.limit.unwrap_or(100).clamp(1, 500) as usize);
        Ok(cards)
    }

    pub fn respond(
        &self,
        conn: &ConnectionHandle,
        p: &ApprovalRespondParams,
    ) -> Result<Approval, JsonRpcError> {
        let mut state = self.lock();
        if !conn.is_ui() || !state.subscribers.contains_key(&conn.id()) {
            return Err(error(RpcErrorKind::Unauthorized));
        }
        let at = now_ms();
        if !(at.saturating_sub(5000)..=at).contains(&p.gesture_at)
            || match p.option {
                ApprovalOption::DenyWithMessage => p.message.as_ref().is_none_or(|m| {
                    m.is_empty()
                        || m.chars().count() > 1000
                        || m.chars().any(|c| c.is_control() && c != '\n' && c != '\t')
                }),
                _ => p.message.is_some(),
            }
            || (p.suggestion_index.is_some() && p.option != ApprovalOption::AllowSession)
        {
            return Err(error(RpcErrorKind::InvalidParams));
        }
        let Some(card) = state.cards.get(&p.approval_id) else {
            let existing = self
                .store
                .read_conn()
                .and_then(|conn| {
                    sb_store::queries::query_approvals(
                        &conn,
                        &ApprovalHistoryParams::default(),
                        Some(&p.approval_id),
                    )
                })
                .unwrap_or_default();
            return Err(error(if existing.is_empty() {
                RpcErrorKind::ApprovalNotFound
            } else {
                RpcErrorKind::ApprovalAlreadyResolved
            }));
        };
        if card.view.status != ApprovalStatus::Pending {
            return Err(error(RpcErrorKind::ApprovalAlreadyResolved));
        }
        if !card.view.options.contains(&p.option) || (card.held.is_none() && card.codex.is_none()) {
            return Err(error(RpcErrorKind::ApprovalOptionUnsupported));
        }
        let Some(card) = state.cards.remove(&p.approval_id) else {
            return Err(error(RpcErrorKind::ApprovalNotFound));
        };
        self.dispatch_authorized(&mut state, conn, p, card)
    }

    #[allow(clippy::too_many_lines)]
    fn dispatch_authorized(
        &self,
        state: &mut Cards,
        conn: &ConnectionHandle,
        p: &ApprovalRespondParams,
        mut card: Card,
    ) -> Result<Approval, JsonRpcError> {
        if let Some(codex) = &card.codex {
            let now = Instant::now();
            if now >= codex.deadline || !codex.offer.is_open() {
                self.resolve(
                    state,
                    card,
                    ApprovalStatus::TimeoutNative,
                    ApprovalResolvedBy::Agent,
                    None,
                    "channel_closed",
                    &["channel_failed"],
                );
                return Err(error(RpcErrorKind::ApprovalChannelClosed));
            }
            if p.option == ApprovalOption::AnswerInPane {
                return Ok(self.resolve(
                    state,
                    card,
                    ApprovalStatus::AnsweredInPane,
                    ApprovalResolvedBy::Inbox,
                    Some(p.option),
                    "gesture",
                    &["responded"],
                ));
            }
            let Some(choice) = Choice::from_approval(p.option, codex.offer.request.session_allowed)
            else {
                state.cards.insert(p.approval_id.clone(), card);
                return Err(error(RpcErrorKind::ApprovalOptionUnsupported));
            };
            let status = match choice {
                Choice::Accept => ApprovalStatus::Allowed,
                Choice::AcceptForSession => ApprovalStatus::AllowedSession,
                Choice::Decline => ApprovalStatus::Denied,
                Choice::Cancel => ApprovalStatus::CancelledTurn,
            };
            let gesture_left = 5000i64
                .saturating_sub(now_ms().saturating_sub(p.gesture_at))
                .max(0);
            let deadline = codex
                .deadline
                .min(now + Duration::from_millis(u64::try_from(gesture_left).unwrap_or(0)));
            // Constructing this type is restricted to this gesture-checked RPC handler.
            if !conn.is_ui()
                || !codex.offer.queue(CodexDecision {
                    choice,
                    conn: conn.clone(),
                    deadline,
                })
            {
                self.resolve(
                    state,
                    card,
                    ApprovalStatus::Expired,
                    ApprovalResolvedBy::Daemon,
                    None,
                    "channel_closed",
                    &["channel_failed"],
                );
                return Err(error(RpcErrorKind::ApprovalChannelClosed));
            }
            let view = self.resolve(
                state,
                card,
                status,
                ApprovalResolvedBy::Inbox,
                Some(p.option),
                "gesture",
                &["responded"],
            );
            return Ok(view);
        }
        let Some(hold) = &mut card.held else {
            state.cards.insert(p.approval_id.clone(), card);
            return Err(error(RpcErrorKind::ApprovalOptionUnsupported));
        };
        if let Some(status) = hold.terminal_at(Instant::now()) {
            self.resolve(
                state,
                card,
                status,
                ApprovalResolvedBy::Agent,
                None,
                "channel_closed",
                &["channel_failed"],
            );
            return Err(error(RpcErrorKind::ApprovalChannelClosed));
        }
        let encoded = hold.encode_decision(p);
        let Some(decision) = encoded else {
            state.cards.insert(p.approval_id.clone(), card);
            return Err(error(RpcErrorKind::ApprovalOptionUnsupported));
        };
        if !conn.is_ui()
            || hold.terminal_at(Instant::now()).is_some()
            || hold
                .reply
                .take()
                .is_none_or(|reply| reply.send(decision.body).is_err())
        {
            self.resolve(
                state,
                card,
                ApprovalStatus::Expired,
                ApprovalResolvedBy::Daemon,
                None,
                "channel_closed",
                &["channel_failed"],
            );
            return Err(error(RpcErrorKind::ApprovalChannelClosed));
        }
        if matches!(
            decision.status,
            ApprovalStatus::Allowed | ApprovalStatus::AllowedSession
        ) {
            card.allowed_tool_hash = Some(hold.tool_hash);
        }
        if decision.status == ApprovalStatus::AllowedSession {
            card.session_rule_hash = Some(hold.tool_hash);
        }
        card.view.message = p.message.as_ref().map(|text| self.redactor.redact(text));
        Ok(self.resolve(
            state,
            card,
            decision.status,
            ApprovalResolvedBy::Inbox,
            Some(p.option),
            "gesture",
            &["responded", "channel_written"],
        ))
    }

    #[allow(clippy::too_many_arguments)]
    fn resolve(
        &self,
        state: &mut Cards,
        mut card: Card,
        status: ApprovalStatus,
        by: ApprovalResolvedBy,
        option: Option<ApprovalOption>,
        reason: &'static str,
        events: &'static [&'static str],
    ) -> Approval {
        let codex_lock = card.codex.take().is_some_and(|hold| {
            if !matches!(
                status,
                ApprovalStatus::Allowed
                    | ApprovalStatus::AllowedSession
                    | ApprovalStatus::Denied
                    | ApprovalStatus::CancelledTurn
            ) {
                hold.offer.withdraw();
            }
            true
        });
        let claude_lock = card.held.take().is_some_and(|mut hold| {
            hold.release();
            true
        });
        if claude_lock || codex_lock {
            let outcome = match status {
                ApprovalStatus::Allowed => ApprovalOutcome::Allowed,
                ApprovalStatus::AllowedSession => ApprovalOutcome::AllowedSession,
                ApprovalStatus::Denied => ApprovalOutcome::Denied,
                ApprovalStatus::CancelledTurn => ApprovalOutcome::CancelledTurn,
                ApprovalStatus::TimeoutNative => ApprovalOutcome::TimeoutNative,
                ApprovalStatus::AnsweredInPane => ApprovalOutcome::AnsweredInPane,
                ApprovalStatus::Withdrawn => ApprovalOutcome::Withdrawn,
                ApprovalStatus::Expired | ApprovalStatus::Pending => ApprovalOutcome::Expired,
            };
            state
                .resolved
                .entry(card.view.session_id.clone())
                .or_default()
                .push(Resolution {
                    id: card.view.approval_id.clone(),
                    source: card.source,
                    outcome,
                });
        }
        if status == ApprovalStatus::TimeoutNative {
            card.view.options = vec![ApprovalOption::AnswerInPane];
        }
        card.view.status = status;
        card.view.resolved_at = Some(now_ms());
        card.view.resolved_by = Some(by);
        self.save(&card, option, reason, events);
        notify(state, "approval.resolved", &card.view);
        let view = card.view.clone();
        state.cards.insert(view.approval_id.clone(), card);
        view
    }

    fn save(
        &self,
        card: &Card,
        option: Option<ApprovalOption>,
        reason: &'static str,
        events: &'static [&'static str],
    ) {
        self.audit(card, option, reason, events);
        let created = events.contains(&"created");
        let _ = append_timeline_event(
            &self.store,
            NewTimelineEvent {
                session_id: &card.view.session_id,
                run_id: Some(&card.run_id),
                at: now_ms(),
                kind: if created {
                    TimelineEventKind::ApprovalRequested
                } else {
                    TimelineEventKind::ApprovalResolved
                },
                source: card.source,
                summary: if created {
                    "Approval requested"
                } else {
                    "Approval resolved"
                },
                data: None,
            },
        );
    }
    fn audit(
        &self,
        card: &Card,
        option: Option<ApprovalOption>,
        reason: &'static str,
        events: &'static [&'static str],
    ) {
        let _ = self.store.writer().try_send(WriteOp::SaveApproval {
            run_id: card.run_id.clone(),
            approval: Box::new(card.view.clone()),
            option,
            reason,
            events,
        });
    }
}

fn has_ui(state: &Cards) -> bool {
    state.subscribers.values().any(ConnectionHandle::is_ui)
}

fn notify(state: &Cards, method: &str, view: &Approval) {
    for conn in state.subscribers.values() {
        conn.send_notification(method, json!({"approval": view}));
    }
}

pub(crate) fn error(kind: RpcErrorKind) -> JsonRpcError {
    JsonRpcError {
        code: kind.code(),
        message: kind.as_str().into(),
        data: Some(json!({"kind": kind})),
    }
}

#[cfg(test)]
#[path = "approvals_tests.rs"]
mod tests;

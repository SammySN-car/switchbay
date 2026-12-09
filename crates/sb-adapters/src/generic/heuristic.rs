//! Generic screen & output-burst heuristic detector (`05 §5`, `sb-adapters::generic::heuristic`).

use regex::Regex;
use sb_protocol::{NeedsYouKind, Source, StateName};
use sb_state::ClaimInput;

/// Timing & prompt pattern configuration for generic heuristics (`05 §5`, `06 §6`).
#[derive(Debug, Clone)]
pub struct HeuristicConfig {
    /// Bytes written within `working_ttl_ms` emit `Working(heuristic)` (default `1500 ms`).
    pub working_ttl_ms: i64,
    /// Quiet period before matching `prompt_patterns` on bottom 6 rows (default `3000 ms`).
    pub quiet_ms: i64,
    /// Bottom screen row regexes from preset `prompt_patterns`.
    pub prompt_patterns: Vec<String>,
}

impl Default for HeuristicConfig {
    fn default() -> Self {
        Self {
            working_ttl_ms: 1500,
            quiet_ms: 3000,
            prompt_patterns: Vec::new(),
        }
    }
}

/// Stateful-free evaluator inspecting output timestamps and bottom 6 screen rows (`05 §5`).
#[derive(Debug, Clone)]
pub struct HeuristicEvaluator {
    cfg: HeuristicConfig,
    compiled: Vec<Regex>,
}

impl HeuristicEvaluator {
    /// Compiles `cfg.prompt_patterns`.
    ///
    /// # Errors
    /// Returns [`regex::Error`] if a preset regex fails to compile.
    pub fn new(cfg: HeuristicConfig) -> Result<Self, regex::Error> {
        let mut compiled = Vec::with_capacity(cfg.prompt_patterns.len());
        for pat in &cfg.prompt_patterns {
            compiled.push(Regex::new(pat)?);
        }
        Ok(Self { cfg, compiled })
    }

    /// Evaluates current screen lines and last output timestamp per `05 §5`:
    /// - Output in the last `1.5 s` -> `Working(heuristic)`
    /// - Quiet `>= 3 s` + match in bottom 6 rows -> `NeedsYou{permission}(heuristic)`
    /// - Otherwise -> `None` (never emits `Idle` from heuristics alone)
    #[must_use]
    pub fn evaluate(
        &self,
        now_ms: i64,
        last_output_at: Option<i64>,
        screen_lines: &[&str],
    ) -> Option<ClaimInput> {
        let elapsed = last_output_at.map(|ts| now_ms.saturating_sub(ts))?;
        if elapsed < self.cfg.working_ttl_ms {
            return Some(ClaimInput {
                source: Source::Heuristic,
                state: StateName::Working,
                needs_you_kind: None,
                error_kind: None,
                detail: Some("recent output".to_string()),
                lock: None,
                exit_code: None,
            });
        }

        if elapsed >= self.cfg.quiet_ms && !self.compiled.is_empty() {
            let start = screen_lines.len().saturating_sub(6);
            for row in &screen_lines[start..] {
                let clean = row.trim_end();
                if let Some(matched) = self.compiled.iter().find(|re| re.is_match(clean)) {
                    let _ = matched;
                    return Some(ClaimInput {
                        source: Source::Heuristic,
                        state: StateName::NeedsYou,
                        needs_you_kind: Some(NeedsYouKind::Permission),
                        error_kind: None,
                        detail: Some(clean.to_string()),
                        lock: None,
                        exit_code: None,
                    });
                }
            }
        }

        None
    }
}

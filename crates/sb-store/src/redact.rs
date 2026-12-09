use regex::{Regex, RegexSet};

/// Redacts secrets from stored and displayed strings per [`12 §5.2`](../../../docs/12-security-privacy.md#52-redaction-crate-sb-storeredact-applied-before-display-and-storage).
#[derive(Debug, Clone)]
pub struct Redactor {
    set: RegexSet,
    rules: Vec<(Regex, String)>,
}

impl Default for Redactor {
    fn default() -> Self {
        Self::new(&[]).unwrap_or_else(|_| Self {
            set: RegexSet::empty(),
            rules: Vec::new(),
        })
    }
}

impl Redactor {
    /// Builds a [`Redactor`] with all built-in patterns plus optional user-configured regexes.
    ///
    /// # Errors
    /// Returns a `regex::Error` if any user-supplied pattern fails to compile.
    pub fn new(user_patterns: &[String]) -> Result<Self, regex::Error> {
        let builtins: &[(&str, &str)] = &[
            (
                r"-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z ]*PRIVATE KEY-----",
                "«redacted:private_key»",
            ),
            (r"sk-ant-[A-Za-z0-9_-]{20,}", "«redacted:anthropic_key»"),
            (r"sk-(proj-)?[A-Za-z0-9_-]{20,}", "«redacted:openai_key»"),
            (r"AIza[0-9A-Za-z_-]{35}", "«redacted:google_api_key»"),
            (r"gh[pousr]_[A-Za-z0-9]{36,}", "«redacted:github_token»"),
            (r"github_pat_[A-Za-z0-9_]{22,}", "«redacted:github_token»"),
            (r"AKIA[0-9A-Z]{16}", "«redacted:aws_key»"),
            (r"xox[abprs]-[A-Za-z0-9-]{10,}", "«redacted:slack_token»"),
            (
                r"eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}",
                "«redacted:jwt»",
            ),
            (
                r"Authorization:\s*(Bearer|Basic)\s+\S+",
                "Authorization: $1 «redacted:auth_header»",
            ),
            (r"://[^/\s:@]+:[^/\s@]+@", "://«redacted:url_credentials»@"),
            (
                r"(?i)\b([A-Z0-9_]*(?:TOKEN|SECRET|PASSWORD|PASSWD|API_KEY|APIKEY|PRIVATE_KEY)[A-Z0-9_]*)\s*[=:]\s*\S+",
                "$1=«redacted:secret»",
            ),
        ];

        let mut all_pats = Vec::with_capacity(builtins.len() + user_patterns.len());
        let mut rules = Vec::with_capacity(builtins.len() + user_patterns.len());
        for (pat, rep) in builtins {
            all_pats.push((*pat).to_string());
            rules.push((Regex::new(pat)?, (*rep).to_string()));
        }
        for pat in user_patterns {
            all_pats.push(pat.clone());
            rules.push((Regex::new(pat)?, "«redacted:custom»".to_string()));
        }
        let set = RegexSet::new(all_pats)?;
        Ok(Self { set, rules })
    }

    /// Replaces matching secrets in `input` with `«redacted:<kind>»`.
    #[must_use]
    pub fn redact(&self, input: &str) -> String {
        let matches = self.set.matches(input);
        if !matches.matched_any() {
            return input.to_string();
        }
        let mut out = input.to_string();
        for idx in matches {
            let (re, rep) = &self.rules[idx];
            if re.is_match(&out) {
                out = re.replace_all(&out, rep.as_str()).into_owned();
            }
        }
        out
    }

    /// Redacts optional text and truncates to `max_chars` Unicode scalar values.
    #[must_use]
    pub fn redact_truncated(&self, input: &str, max_chars: usize) -> String {
        let redacted = self.redact(input);
        if redacted.chars().count() <= max_chars {
            return redacted;
        }
        let mut s: String = redacted.chars().take(max_chars.saturating_sub(1)).collect();
        s.push('…');
        s
    }
}

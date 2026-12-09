use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::{File, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Record};
use tracing::{Event, Id, Subscriber};
use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::layer::{Context, SubscriberExt};
use tracing_subscriber::registry::LookupSpan;
use tracing_subscriber::{EnvFilter, Layer};

/// Maximum single log file size before rotation (10 MiB per `10 §5`).
pub const MAX_LOG_FILE_BYTES: u64 = 10 * 1024 * 1024;

/// Strictly allowlisted log fields ([`13 §4`](../../../docs/13-repo-build-release.md#4-coding-standards), [`12 T15`](../../../docs/12-security-privacy.md#2-trust-boundaries-and-threat-model)).
///
/// Fields such as `prompt`, `input`, `output`, `text`, `message`, `body`, `payload`, `token`,
/// `secret`, and `password` are intentionally omitted and never recorded.
pub const ALLOWED_LOG_FIELDS: &[&str] = &[
    "session_id",
    "run_id",
    "approval_id",
    "handoff_id",
    "profile_id",
    "agent",
    "event",
    "kind",
    "source",
    "state",
    "size",
    "bytes",
    "count",
    "duration_ms",
    "code",
    "exit_code",
    "port",
    "pid",
    "host",
    "launch_mode",
    "check_id",
    "error",
    "reason",
    "version",
    "method",
    "stream_id",
    "seq",
    "msg",
    "file",
    "line",
];

#[must_use]
pub fn is_allowed_field(name: &str) -> bool {
    ALLOWED_LOG_FIELDS.contains(&name)
}

#[derive(Default)]
struct AllowlistVisitor {
    fields: BTreeMap<String, Value>,
}

impl Visit for AllowlistVisitor {
    fn record_i64(&mut self, field: &Field, value: i64) {
        if is_allowed_field(field.name()) {
            self.fields
                .insert(field.name().to_string(), Value::from(value));
        }
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        if is_allowed_field(field.name()) {
            self.fields
                .insert(field.name().to_string(), Value::from(value));
        }
    }

    fn record_bool(&mut self, field: &Field, value: bool) {
        if is_allowed_field(field.name()) {
            self.fields
                .insert(field.name().to_string(), Value::from(value));
        }
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        if is_allowed_field(field.name()) {
            self.fields
                .insert(field.name().to_string(), Value::from(value));
        }
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if is_allowed_field(field.name()) {
            let mut s = String::new();
            let _ = write!(s, "{value:?}");
            self.fields.insert(field.name().to_string(), Value::from(s));
        }
    }
}

#[derive(Default, Clone)]
struct SpanFields(BTreeMap<String, Value>);

/// Rolling file writer that rotates at `max_bytes` and keeps at most `max_files` generations.
pub struct SizeRollingWriter {
    base_path: PathBuf,
    max_bytes: u64,
    max_files: usize,
    state: Mutex<WriterState>,
}

struct WriterState {
    file: File,
    written: u64,
}

impl SizeRollingWriter {
    /// Opens `<log_dir>\<file_name>` for append with size-based rotation.
    ///
    /// # Errors
    /// Returns an `std::io::Error` if creating `log_dir` or opening the log file fails.
    pub fn open(
        log_dir: &Path,
        file_name: &str,
        max_bytes: u64,
        max_files: usize,
    ) -> std::io::Result<Self> {
        std::fs::create_dir_all(log_dir)?;
        let base_path = log_dir.join(file_name);
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&base_path)?;
        let written = file.metadata()?.len();
        Ok(Self {
            base_path,
            max_bytes: max_bytes.max(1024),
            max_files: max_files.max(1),
            state: Mutex::new(WriterState { file, written }),
        })
    }

    fn rotate_locked(&self, state: &mut WriterState) -> std::io::Result<()> {
        state.file.flush()?;
        for idx in (1..self.max_files).rev() {
            let src = if idx == 1 {
                self.base_path.clone()
            } else {
                rotated_path(&self.base_path, idx - 1)
            };
            let dst = rotated_path(&self.base_path, idx);
            if src.exists() {
                if dst.exists() {
                    let _ = std::fs::remove_file(&dst);
                }
                let _ = std::fs::rename(&src, &dst);
            }
        }
        state.file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&self.base_path)?;
        state.written = 0;
        Ok(())
    }
}

impl std::io::Write for SizeRollingWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| std::io::Error::other("log mutex poisoned"))?;
        if guard.written + (buf.len() as u64) > self.max_bytes && guard.written > 0 {
            self.rotate_locked(&mut guard)?;
        }
        let n = guard.file.write(buf)?;
        guard.written += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| std::io::Error::other("log mutex poisoned"))?;
        guard.file.flush()
    }
}

fn rotated_path(base: &Path, index: usize) -> PathBuf {
    let name = base
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("switchbayd.log");
    base.with_file_name(format!("{name}.{index}"))
}

/// JSON-lines `tracing` layer enforcing [`ALLOWED_LOG_FIELDS`].
pub struct AllowlistJsonLayer<W> {
    writer: Arc<Mutex<W>>,
}

impl<W> AllowlistJsonLayer<W> {
    pub fn new(writer: W) -> Self {
        Self {
            writer: Arc::new(Mutex::new(writer)),
        }
    }
}

impl<S, W> Layer<S> for AllowlistJsonLayer<W>
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    W: std::io::Write + Send + 'static,
{
    fn on_new_span(&self, attrs: &Attributes<'_>, id: &Id, ctx: Context<'_, S>) {
        let mut visitor = AllowlistVisitor::default();
        attrs.record(&mut visitor);
        if let Some(span) = ctx.span(id) {
            span.extensions_mut().insert(SpanFields(visitor.fields));
        }
    }

    fn on_record(&self, id: &Id, values: &Record<'_>, ctx: Context<'_, S>) {
        let mut visitor = AllowlistVisitor::default();
        values.record(&mut visitor);
        if let Some(span) = ctx.span(id) {
            let mut ext = span.extensions_mut();
            if let Some(existing) = ext.get_mut::<SpanFields>() {
                existing.0.extend(visitor.fields);
            } else {
                ext.insert(SpanFields(visitor.fields));
            }
        }
    }

    fn on_event(&self, event: &Event<'_>, ctx: Context<'_, S>) {
        let mut fields = BTreeMap::new();
        if let Some(scope) = ctx.event_scope(event) {
            for span in scope.from_root() {
                if let Some(sf) = span.extensions().get::<SpanFields>() {
                    for (k, v) in &sf.0 {
                        fields.insert(k.clone(), v.clone());
                    }
                }
            }
        }

        let mut visitor = AllowlistVisitor::default();
        event.record(&mut visitor);
        fields.extend(visitor.fields);

        let meta = event.metadata();
        let ts_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0_i64, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));

        let record = serde_json::json!({
            "ts": ts_ms,
            "level": meta.level().as_str(),
            "target": meta.target(),
            "fields": fields,
        });

        if let Ok(mut line) = serde_json::to_string(&record) {
            line.push('\n');
            if let Ok(mut guard) = self.writer.lock() {
                let _ = guard.write_all(line.as_bytes());
                let _ = guard.flush();
            }
        }
    }
}

/// Initializes the global `tracing` subscriber writing allowlisted JSON lines to `<log_dir>\switchbayd.log`.
///
/// # Errors
/// Returns an error if opening the log file or setting the global subscriber fails.
pub fn init_daemon_logging(
    log_dir: &Path,
    level: &str,
    max_files: usize,
) -> Result<WorkerGuard, Box<dyn std::error::Error + Send + Sync>> {
    let rolling =
        SizeRollingWriter::open(log_dir, "switchbayd.log", MAX_LOG_FILE_BYTES, max_files)?;
    let (non_blocking, guard) = tracing_appender::non_blocking(rolling);
    let filter = EnvFilter::try_new(level).unwrap_or_else(|_| EnvFilter::new("info"));
    let subscriber = tracing_subscriber::registry()
        .with(filter)
        .with(AllowlistJsonLayer::new(non_blocking));
    tracing::subscriber::set_global_default(subscriber)?;
    Ok(guard)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct BufWriter(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for BufWriter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().expect("buf lock").extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn allowlist_drops_forbidden_fields_and_keeps_allowed_ids() {
        let buf = BufWriter::default();
        let layer = AllowlistJsonLayer::new(buf.clone());
        let subscriber = tracing_subscriber::registry().with(layer);

        tracing::subscriber::with_default(subscriber, || {
            let span = tracing::info_span!(
                "session",
                session_id = "ses_01ABC",
                run_id = "run_01DEF",
                prompt = "do not log this prompt"
            );
            let _guard = span.enter();
            tracing::info!(
                event = "hook_received",
                size = 412_u64,
                duration_ms = 12_u64,
                prompt = "secret prompt",
                input = "secret input",
                output = "secret output",
                text = "secret text",
                message = "secret message",
                "ignored format message"
            );
        });

        let raw = String::from_utf8(buf.0.lock().expect("buf").clone()).expect("utf8");
        let parsed: Value = serde_json::from_str(raw.trim()).expect("valid json line");
        let fields = parsed["fields"].as_object().expect("fields object");

        assert_eq!(
            fields.get("session_id").and_then(Value::as_str),
            Some("ses_01ABC")
        );
        assert_eq!(
            fields.get("run_id").and_then(Value::as_str),
            Some("run_01DEF")
        );
        assert_eq!(
            fields.get("event").and_then(Value::as_str),
            Some("hook_received")
        );
        assert_eq!(fields.get("size").and_then(Value::as_u64), Some(412));
        assert_eq!(fields.get("duration_ms").and_then(Value::as_u64), Some(12));

        for forbidden in ["prompt", "input", "output", "text", "message"] {
            assert!(
                !fields.contains_key(forbidden),
                "forbidden field `{forbidden}` must not appear in log output: {raw}"
            );
        }
        assert!(!raw.contains("secret prompt"));
        assert!(!raw.contains("ignored format message"));
    }

    #[test]
    fn rolling_writer_rotates_and_caps_max_files() {
        let dir = std::env::temp_dir().join(format!("sb-log-rotate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut writer = SizeRollingWriter::open(&dir, "switchbayd.log", 1024, 3).expect("open");

        let chunk = vec![b'x'; 600];
        for _ in 0..8 {
            writer.write_all(&chunk).expect("write");
        }
        writer.flush().expect("flush");

        assert!(dir.join("switchbayd.log").exists());
        assert!(dir.join("switchbayd.log.1").exists());
        assert!(dir.join("switchbayd.log.2").exists());
        assert!(!dir.join("switchbayd.log.3").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

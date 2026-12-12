//! Send Claude quota samples without waiting to run the user's statusline.

use std::io::{self, Write as _};
use std::path::Path;
use std::time::Duration;

use super::{Endpoint, Json, field, job, report};

pub(super) fn relay(config: &Json<'_>, input: &[u8], root: &Path, truncated: bool) {
    let parsed = Json::parse(input);
    std::thread::scope(|scope| {
        if let Some(endpoint) = field(config, "endpoint").and_then(Endpoint::parse) {
            scope.spawn(move || {
                let budget = Duration::from_millis(300);
                if endpoint
                    .post("claude", "statusline", input, truncated, budget)
                    .is_err()
                {
                    report(root, "post_failed");
                }
            });
        }
        if let Some(bytes) = output(config, parsed.as_ref(), input, root) {
            let _ = io::stdout().write_all(&bytes);
        }
    });
}

fn output(
    config: &Json<'_>,
    parsed: Option<&Json<'_>>,
    input: &[u8],
    root: &Path,
) -> Option<Vec<u8>> {
    if let Some(chain) = config.get("statuslineChain")
        && let Some(command) = field(chain, "command")
    {
        let cwd = parsed.and_then(|payload| field(payload.get("workspace")?, "current_dir"));
        return job::statusline(
            command,
            field(chain, "fallbackShell"),
            cwd,
            root,
            parsed.and_then(|payload| field(payload, "version")),
            input,
        );
    }
    let payload = parsed?;
    let model = field(payload.get("model")?, "display_name")?;
    let usage = payload
        .get("context_window")
        .and_then(|context| context.get("used_percentage"))
        .and_then(Json::number);
    Some(
        usage
            .map_or_else(
                || format!("{model}\n"),
                |usage| format!("{model} · {usage}% ctx\n"),
            )
            .into_bytes(),
    )
}

//! Runtime self-check attachments for `diag.collect` (`16 §1.6`, `C-28`).

use std::fmt::Write;
use std::path::Path;

use sb_protocol::DiagCollectResult;

use crate::selfcheck::{ScopeCapsFile, SelfCheckCache, SelfCheckScope};

pub(crate) fn collect_self_check_cache(cache_dir: &Path) -> DiagCollectResult {
    let mut text = String::new();
    for scope in SelfCheckScope::all() {
        let path = SelfCheckCache::file_path(cache_dir, scope);
        if let Ok(contents) = std::fs::read_to_string(path)
            && serde_json::from_str::<ScopeCapsFile>(&contents).is_ok()
        {
            let _ = writeln!(text, "{}-caps.json\n{contents}\n", scope.as_str());
        }
    }
    DiagCollectResult { text }
}

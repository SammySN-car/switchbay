#![forbid(unsafe_code)]

use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .ok_or("missing repo root")?;
    let ts_dir = repo_root.join("app/src/lib/protocol/generated");
    if ts_dir.exists() {
        for entry in std::fs::read_dir(&ts_dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) == Some("ts") {
                std::fs::remove_file(path)?;
            }
        }
    }
    sb_protocol::export_typescript(&ts_dir)?;

    let schema_dir = manifest_dir.join("schema");
    std::fs::create_dir_all(&schema_dir)?;
    let schema_json = sb_protocol::generate_json_schema_pretty()?;
    std::fs::write(schema_dir.join("protocol.schema.json"), schema_json)?;
    Ok(())
}

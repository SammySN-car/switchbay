#![forbid(unsafe_code)]

use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let schema_dir = manifest_dir.join("schema");
    std::fs::create_dir_all(&schema_dir)?;
    let schema_json = sb_protocol::generate_json_schema_pretty()?;
    std::fs::write(schema_dir.join("protocol.schema.json"), schema_json)?;
    Ok(())
}

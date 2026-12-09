//! Versioned daemon payload copy and SHA-256 manifest verification (SC-H08).

use std::path::{Path, PathBuf};

use sb_ipc::payload::{PAYLOAD_MANIFEST_FILE, PayloadError, PayloadManifest, verify_payload_dir};
use sb_ipc::security::{create_dir_user_only, write_file_user_only};

/// Ensures `<data>\bin\<version>\` exists with all files matching `embedded_manifest`.
///
/// Per SC-H08 (`docs/16-runtime-self-checks.md`):
/// - If `<data>\bin\<version>\` already verifies against `embedded_manifest`, returns it.
/// - Otherwise copies the payload from `install_dir` (once) and re-verifies; if still bad or
///   `install_dir` is tampered, refuses with [`PayloadError::Tampered`].
///
/// # Errors
/// Returns [`PayloadError`] if files are missing or fail SHA-256 verification.
pub fn ensure_versioned_payload(
    install_dir: &Path,
    data_bin_dir: &Path,
    embedded_manifest: &PayloadManifest,
) -> Result<PathBuf, PayloadError> {
    let version_dir = data_bin_dir.join(&embedded_manifest.version);

    if version_dir.is_dir() && verify_manifest_and_dir(&version_dir, embedded_manifest).is_ok() {
        return Ok(version_dir);
    }

    // Re-copy from `install_dir` once after checking `install_dir` itself against embedded_manifest.
    verify_payload_dir(install_dir, embedded_manifest)?;
    create_dir_user_only(data_bin_dir)?;
    create_dir_user_only(&version_dir)?;

    for file_name in embedded_manifest.files.keys() {
        let src = install_dir.join(file_name);
        let bytes = std::fs::read(&src)?;
        write_file_user_only(&version_dir.join(file_name), &bytes)?;
    }

    let manifest_bytes = serde_json::to_vec_pretty(embedded_manifest)
        .map_err(|e| PayloadError::ManifestParse(e.to_string()))?;
    write_file_user_only(&version_dir.join(PAYLOAD_MANIFEST_FILE), &manifest_bytes)?;

    verify_manifest_and_dir(&version_dir, embedded_manifest)?;
    Ok(version_dir)
}

fn verify_manifest_and_dir(
    dir: &Path,
    embedded_manifest: &PayloadManifest,
) -> Result<(), PayloadError> {
    let on_disk = PayloadManifest::read_from_dir(dir)?;
    if on_disk != *embedded_manifest {
        return Err(PayloadError::Tampered {
            file: PAYLOAD_MANIFEST_FILE.to_string(),
            expected: embedded_manifest.version.clone(),
            actual: on_disk.version,
        });
    }
    verify_payload_dir(dir, embedded_manifest)
}

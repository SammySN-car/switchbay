use std::collections::BTreeMap;

use sb_ipc::payload::{PayloadError, PayloadManifest};
use sb_ipc::security::{current_user_sid, inspect_dacl_sddl, sddl_sid_form, sha256_hex};
use switchbay_app_lib::payload::ensure_versioned_payload;

#[test]
fn app_copies_verifies_and_recovers_or_refuses_tampered_payload() {
    let temp = tempfile::Builder::new()
        .prefix("sb-app-payload-")
        .tempdir()
        .expect("create payload test directory");
    let base = temp.path();
    let install_dir = base.join("install");
    let data_bin_dir = base.join("data_bin");
    std::fs::create_dir_all(&install_dir).expect("mkdir install");

    let daemon_bytes = b"daemon-payload-bytes";
    let hook_bytes = b"hook-payload-bytes";
    std::fs::write(install_dir.join("switchbayd.exe"), daemon_bytes).expect("write daemon");
    std::fs::write(install_dir.join("switchbay-hook.exe"), hook_bytes).expect("write hook");

    let mut files = BTreeMap::new();
    files.insert("switchbayd.exe".to_string(), sha256_hex(daemon_bytes));
    files.insert("switchbay-hook.exe".to_string(), sha256_hex(hook_bytes));
    let manifest = PayloadManifest {
        version: "0.1.0".to_string(),
        files,
    };

    let version_dir = ensure_versioned_payload(&install_dir, &data_bin_dir, &manifest)
        .expect("initial copy and verify");
    assert_eq!(version_dir, data_bin_dir.join("0.1.0"));

    let sid = sddl_sid_form(&current_user_sid().expect("sid"));
    let sddl = inspect_dacl_sddl(&version_dir).expect("dir sddl");
    assert!(
        sddl == format!("D:P(A;OICI;FA;;;{sid})") || sddl == format!("D:PAI(A;OICI;FA;;;{sid})"),
        "unexpected dir sddl: {sddl}"
    );

    // Tamper the cached `<data>\bin\0.1.0\switchbayd.exe`: should self-heal once from install_dir.
    std::fs::write(version_dir.join("switchbayd.exe"), b"corrupt").expect("tamper cached");
    ensure_versioned_payload(&install_dir, &data_bin_dir, &manifest)
        .expect("re-copy heals tampered cache");
    assert_eq!(
        std::fs::read(version_dir.join("switchbayd.exe")).expect("read healed"),
        daemon_bytes
    );

    // Tamper install_dir itself AND cached copy: must refuse loudly.
    std::fs::write(version_dir.join("switchbayd.exe"), b"corrupt").expect("tamper cached 2");
    std::fs::write(install_dir.join("switchbayd.exe"), b"tampered-install")
        .expect("tamper install");
    let err = ensure_versioned_payload(&install_dir, &data_bin_dir, &manifest)
        .expect_err("tampered install dir must be refused");
    assert!(matches!(err, PayloadError::Tampered { .. }));
}

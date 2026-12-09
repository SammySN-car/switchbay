use std::collections::BTreeMap;

use sb_daemon::paths::{DaemonMetadata, PathsError, SwitchbayPaths, verify_daemon_payload};
use sb_ipc::payload::{PAYLOAD_MANIFEST_FILE, PayloadError, PayloadManifest};
use sb_ipc::security::{current_user_sid, inspect_dacl_sddl, sha256_hex};

#[test]
fn sha256_matches_nist_vectors() {
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn bootstrap_dirs_and_daemon_json_have_user_only_acls() {
    let root = std::env::temp_dir().join(format!("sb-paths-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);

    let paths = SwitchbayPaths::from_data_dir(root.clone());
    paths.bootstrap_dirs().expect("bootstrap dirs");

    let sid = current_user_sid().expect("current sid");
    let expected_ace = format!("(A;OICI;FA;;;{sid})");
    for dir in [
        paths.data_dir.clone(),
        paths.run_dir(),
        paths.sessions_run_dir(),
        paths.cache_dir(),
        paths.logs_dir(),
        paths.bin_dir(),
    ] {
        let actual_sddl = inspect_dacl_sddl(&dir).expect("inspect dir sddl");
        assert!(
            actual_sddl == format!("D:P{expected_ace}")
                || actual_sddl == format!("D:PAI{expected_ace}"),
            "unexpected ACL on {}: {actual_sddl}",
            dir.display()
        );
    }

    let token = DaemonMetadata::generate_token().expect("token");
    assert_eq!(token.len(), 43);
    let meta = DaemonMetadata {
        pid: std::process::id(),
        version: "0.1.0".to_string(),
        protocol_version: "1.0".to_string(),
        pipe: DaemonMetadata::user_pipe_name().expect("pipe name"),
        token: token.clone(),
        started_at: 1_765_180_800_000,
    };
    paths.write_daemon_json(&meta).expect("write daemon.json");
    let file_sddl = inspect_dacl_sddl(&paths.daemon_json_path()).expect("inspect file sddl");
    assert!(
        file_sddl == format!("D:P(A;;FA;;;{sid})") || file_sddl == format!("D:PAI(A;;FA;;;{sid})"),
        "unexpected file ACL: {file_sddl}"
    );

    let read_back = paths.read_daemon_json().expect("read daemon.json");
    assert_eq!(read_back, meta);

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn daemon_payload_verify_refuses_tampered_binary() {
    let bin_dir = std::env::temp_dir().join(format!("sb-payload-daemon-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&bin_dir);
    std::fs::create_dir_all(&bin_dir).expect("mkdir");

    let exe_bytes = b"MZ-fake-daemon";
    std::fs::write(bin_dir.join("switchbayd.exe"), exe_bytes).expect("write exe");

    let mut files = BTreeMap::new();
    files.insert("switchbayd.exe".to_string(), sha256_hex(exe_bytes));
    let manifest = PayloadManifest {
        version: "0.1.0".to_string(),
        files,
    };
    std::fs::write(
        bin_dir.join(PAYLOAD_MANIFEST_FILE),
        serde_json::to_vec_pretty(&manifest).expect("json"),
    )
    .expect("write manifest");

    verify_daemon_payload(&bin_dir, Some(&manifest)).expect("valid payload passes");

    // Tamper with the binary and assert refusal.
    std::fs::write(bin_dir.join("switchbayd.exe"), b"MZ-tampered!").expect("tamper");
    let err = verify_daemon_payload(&bin_dir, Some(&manifest)).expect_err("tampered must fail");
    assert!(matches!(
        err,
        PathsError::Payload(PayloadError::Tampered { .. })
    ));

    let _ = std::fs::remove_dir_all(&bin_dir);
}

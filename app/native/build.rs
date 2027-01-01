//! Embeds the hashes of the daemon files that ship beside the window, and on Windows its icon.

use std::path::Path;

use rune_update::win_install::resources::{Resources, embed};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=SWITCHBAY_BUILD_PAYLOAD_MANIFEST");
    let payload =
        std::env::var_os("SWITCHBAY_BUILD_PAYLOAD_MANIFEST").map_or_else(Vec::new, |manifest| {
            let path = std::path::PathBuf::from(manifest);
            println!("cargo:rerun-if-changed={}", path.display());
            std::fs::read(path).expect("read staged payload manifest")
        });
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("Cargo OUT_DIR"));
    std::fs::write(out.join("switchbay-payload.json"), payload).expect("embed payload manifest");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let version = std::env::var("CARGO_PKG_VERSION").expect("Cargo version");
        let icon = Path::new("icons/icon.ico");
        let manifest = Path::new("Switchbay.manifest");
        let resources = Resources::new(icon, manifest, "Switchbay.exe", &version).names(
            "Switchbay",
            "Switchbay",
            "Switchbay",
        );
        embed(&resources).expect("embed the icon and version");
    }
}

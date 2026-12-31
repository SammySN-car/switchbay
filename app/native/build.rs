//! Embeds the hashes of the daemon files that ship beside the window.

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
}

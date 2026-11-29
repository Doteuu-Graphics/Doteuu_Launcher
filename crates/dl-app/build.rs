//! Windows: puts the app icon and file details into dot-launcher.exe.

use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=assets/dot-launcher.rc");
    println!("cargo:rerun-if-changed=assets/dot-launcher.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let version = env!("CARGO_PKG_VERSION");
    let mut parts = version.split(['.', '-']).map(|p| p.parse::<u16>().unwrap_or(0));
    let (major, minor, patch) = (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    );
    // fill the version into a copy (string defines do not survive RC.EXE's command line)
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let icon = manifest.join("assets").join("dot-launcher.ico");
    let rc = std::fs::read_to_string(manifest.join("assets").join("dot-launcher.rc"))
        .expect("read dot-launcher.rc")
        .replace("VERSION_MAJOR", &major.to_string())
        .replace("VERSION_MINOR", &minor.to_string())
        .replace("VERSION_PATCH", &patch.to_string())
        .replace("VERSION_STR", &format!("\"{version}\""))
        .replace("\"dot-launcher.ico\"", &format!("\"{}\"", icon.display().to_string().replace('\\', "\\\\")));
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("out dir")).join("dot-launcher.rc");
    std::fs::write(&out, rc).expect("write dot-launcher.rc");
    embed_resource::compile(&out, embed_resource::NONE)
        .manifest_optional()
        .expect("Windows resources compile");
}

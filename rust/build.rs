// Embeds the app icon (resource id 1) and version info into TalkToMe.exe.
fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=talktome.rc");
        println!("cargo:rerun-if-changed=../talktome.ico");
        // Missing resource compiler (e.g. a Linux type-check) only costs the icon; MSVC builds always have rc.exe.
        let _ = embed_resource::compile("talktome.rc", embed_resource::NONE).manifest_optional();
        // A linker map next to the exe, so addresses in a crash line can be looked up.
        if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
            if let Some(dir) = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).ancestors().nth(3) {
                println!("cargo:rustc-link-arg-bins=/MAP:{}", dir.join("TalkToMe.map").display());
            }
        }
    }
}

// The app's version comes from the repo's VERSION file (what releases are tagged with and what installed
// copies compare against), and goes into the exe's version info along with the app icon (resource id 1).
fn main() {
    println!("cargo:rerun-if-changed=../VERSION");
    let version =
        std::fs::read_to_string("../VERSION").map(|v| v.trim().to_string()).unwrap_or_else(|_| "0.0.0".into());
    println!("cargo:rustc-env=TTM_VERSION={version}");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=talktome.rc");
        println!("cargo:rerun-if-changed=../talktome.ico");
        let mut nums: Vec<u32> = version.split('.').map(|p| p.parse().unwrap_or(0)).collect();
        nums.resize(4, 0);
        let comma = nums.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
        let manifest = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
        let ico = manifest.parent().unwrap().join("talktome.ico");
        let rc = std::fs::read_to_string("talktome.rc")
            .unwrap()
            .replace("../talktome.ico", &ico.display().to_string().replace('\\', "\\\\"))
            .replace("0,1,0,0", &comma)
            .replace("\"0.1.0\"", &format!("\"{version}\""));
        let out = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("talktome.rc");
        std::fs::write(&out, rc).unwrap();
        // Missing resource compiler (e.g. a Linux type-check) only costs the icon; MSVC builds always have rc.exe.
        let _ = embed_resource::compile(&out, embed_resource::NONE).manifest_optional();
    }
}

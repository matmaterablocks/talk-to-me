//! The speech models: whisper.cpp ggml files, fetched on first use from Hugging Face (pinned to one commit of
//! ggerganov/whisper.cpp and checked against their SHA-256), or copied from IT's ModelSource folder, or
//! already put in place by the installer (a "models" folder next to TalkToMe-Setup.exe).

use std::path::Path;

pub struct Model {
    pub file: &'static str,
    pub name: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

/// Fast: small.en, 8-bit (2x faster than f16 on a laptop GPU, same words).
pub const FAST: Model = Model {
    file: "ggml-small.en-q8_0.bin",
    name: "Fast",
    size: 264_477_561,
    sha256: "67a179f608ea6114bd3fdb9060e762b588a3fb3bd00c4387971be4d177958067",
};

/// Light: base.en, 8-bit. For PCs without a graphics card where Fast takes too long.
pub const LIGHT: Model = Model {
    file: "ggml-base.en-q8_0.bin",
    name: "Light",
    size: 81_781_811,
    sha256: "a4d4a0768075e13cfd7e19df3ae2dbc4a68d37d36a7dad45e8410c9a34f8c87e",
};

/// Accurate: large-v3-turbo, 5-bit (same words as 8-bit, smaller and as fast). Only used with a graphics card.
pub const ACCURATE: Model = Model {
    file: "ggml-large-v3-turbo-q5_0.bin",
    name: "Accurate",
    size: 574_041_195,
    sha256: "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2",
};

const BASE_URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/";

/// Whether `path` holds this model. Checked by size only (hashing 0.5 GB on every start would cost seconds);
/// the hash was checked when it was downloaded or copied.
pub fn present(model: &Model, path: &Path) -> bool {
    std::fs::metadata(path).map(|m| m.len() == model.size).unwrap_or(false)
}

/// Makes sure the model is at `path`. `status` gets short progress lines for the pill (e.g. "42%").
/// A path the settings file points somewhere else (your own model) is only checked for existence.
pub fn ensure(model: &Model, path: &Path, status: &mut dyn FnMut(&str), stop: &dyn Fn() -> bool) -> Result<(), String> {
    if path.file_name().and_then(|n| n.to_str()) != Some(model.file) {
        return if path.is_file() { Ok(()) } else { Err(format!("model file not found: {}", path.display())) };
    }
    if present(model, path) {
        return Ok(());
    }
    let dir = path.parent().ok_or("bad model path")?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let part = path.with_extension("bin.part");
    let policy = crate::policy::get();
    let result = (|| {
        if let Some(src) = &policy.model_source {
            let from = Path::new(src).join(model.file);
            if from.is_file() {
                status(&format!("Copying the {} speech model...", model.name));
                std::fs::copy(&from, &part).map_err(|e| format!("copying {}: {e}", from.display()))?;
                return crate::net::sha256_file(&part);
            }
        }
        if policy.model_downloads == Some(0) {
            return Err(format!(
                "the {} speech model isn't installed and downloads are turned off by IT policy",
                model.name
            ));
        }
        let mb = model.size / 1_000_000;
        status(&format!("Getting the {} speech model ({mb} MB)...", model.name));
        crate::net::download(
            &format!("{BASE_URL}{}", model.file),
            &part,
            &mut |done, _| {
                status(&format!("Getting the {} speech model: {}% of {mb} MB", model.name, done * 100 / model.size))
            },
            stop,
        )
    })();
    let sha = match result {
        Ok(sha) => sha,
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            return Err(e);
        }
    };
    let size = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    if sha != model.sha256 || size != model.size {
        let _ = std::fs::remove_file(&part);
        return Err(format!("{} didn't match its checksum; not using it", model.file));
    }
    let _ = std::fs::remove_file(path);
    std::fs::rename(&part, path).map_err(|e| format!("{}: {e}", path.display()))?;
    crate::log::note(&format!("got {} ({} MB, checksum ok)", model.file, size / 1_000_000));
    Ok(())
}

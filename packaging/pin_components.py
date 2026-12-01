"""Writes packaging/components.json: the exact files the packaged app is allowed to download.

Maintainer tool, run by hand only when moving to a newer GPU library or model version:
    python packaging/pin_components.py
Then review the diff of components.json and commit it. The app downloads nothing that isn't listed there,
and refuses any file whose SHA-256 doesn't match.

- NVIDIA GPU libraries: NVIDIA's own wheels on PyPI (pinned version, the wheel's SHA-256 as published by
  PyPI) and the SHA-256 of every DLL inside, taken from the wheel's signed-off RECORD file.
- Speech models: the Hugging Face repo faster-whisper uses for each name, pinned to one commit, with
  the size and SHA-256 of every file.
"""
from __future__ import annotations

import base64
import hashlib
import io
import json
import sys
import urllib.request
import zipfile
from pathlib import Path

# The CUDA 12 / cuDNN 9 builds that CTranslate2 4.x is built against.
GPU_WHEELS = [("nvidia-cublas-cu12", "12.9.2.10"), ("nvidia-cudnn-cu12", "9.28.1.4")]
# Models the app uses: GPU presets (large-v3-turbo, small.en, tiny.en keeps the GPU awake) and CPU presets.
MODELS = {
    "large-v3-turbo": "mobiuslabsgmbh/faster-whisper-large-v3-turbo",
    "small.en": "Systran/faster-whisper-small.en",
    "base.en": "Systran/faster-whisper-base.en",
    "tiny.en": "Systran/faster-whisper-tiny.en",
}
MODEL_FILES = ("config.json", "preprocessor_config.json", "model.bin", "tokenizer.json",
               "vocabulary.txt", "vocabulary.json")   # what faster-whisper's own download_model fetches
OUT = Path(__file__).resolve().parent / "components.json"


def get(url: str) -> bytes:
    req = urllib.request.Request(url, headers={"User-Agent": "TalkToMe-pin"})
    with urllib.request.urlopen(req, timeout=600) as r:
        return r.read()


def pin_wheel(name: str, version: str) -> dict:
    meta = json.loads(get(f"https://pypi.org/pypi/{name}/{version}/json"))
    f = next(u for u in meta["urls"] if u["filename"].endswith("win_amd64.whl"))
    print(f"downloading {f['filename']} ({f['size'] / 1e6:.0f} MB)", file=sys.stderr)
    data = get(f["url"])
    assert hashlib.sha256(data).hexdigest() == f["digests"]["sha256"], "PyPI hash mismatch"
    z = zipfile.ZipFile(io.BytesIO(data))
    record = next(n for n in z.namelist() if n.endswith(".dist-info/RECORD"))
    dlls = {}
    for line in z.read(record).decode().splitlines():
        path, digest, size = (line.rsplit(",", 2) + ["", ""])[:3]
        if path.lower().endswith(".dll") and digest.startswith("sha256="):
            b = base64.urlsafe_b64decode(digest[7:] + "==")
            actual = hashlib.sha256(z.read(path)).hexdigest()
            assert actual == b.hex(), f"RECORD mismatch for {path}"
            dlls[path] = {"size": int(size), "sha256": b.hex()}
    return {"package": name, "version": version, "url": f["url"], "size": f["size"],
            "sha256": f["digests"]["sha256"], "dlls": dlls}


def pin_model(repo: str) -> dict:
    info = json.loads(get(f"https://huggingface.co/api/models/{repo}/revision/main?blobs=true"))
    rev = info["sha"]
    files = {}
    for s in info["siblings"]:
        name = s["rfilename"]
        if name not in MODEL_FILES:
            continue
        if s.get("lfs"):
            files[name] = {"size": s["lfs"]["size"], "sha256": s["lfs"]["sha256"]}
        else:
            data = get(f"https://huggingface.co/{repo}/resolve/{rev}/{name}")
            files[name] = {"size": len(data), "sha256": hashlib.sha256(data).hexdigest()}
    assert "model.bin" in files, f"{repo} has no model.bin"
    return {"repo": repo, "revision": rev, "files": files}


def main() -> None:
    out = {
        "comment": "Everything the packaged Talk To Me may download. Written by packaging/pin_components.py.",
        "gpu": {"name": "NVIDIA cuBLAS 12 + cuDNN 9", "wheels": [pin_wheel(n, v) for n, v in GPU_WHEELS]},
        "models": {name: pin_model(repo) for name, repo in MODELS.items()},
    }
    OUT.write_text(json.dumps(out, indent=2) + "\n", encoding="utf-8")
    print(f"wrote {OUT}", file=sys.stderr)


if __name__ == "__main__":
    main()

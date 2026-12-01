"""Verified downloads for the packaged Talk To Me: the NVIDIA GPU libraries and the speech models.

The small installer leaves these out (they are about 1.25 GB and 0.1 to 1.6 GB per model), so the app
fetches them the first time it needs them. To keep that safe:

- It can only download the files listed in components.json, which is built into the app. That list
  pins each file to one exact version: NVIDIA's own packages on PyPI (files.pythonhosted.org) for
  the GPU libraries, and one fixed commit of each model on huggingface.co.
- Every download is HTTPS only (redirects to plain http are refused) and checked against the SHA-256
  in that list. A file that doesn't match is deleted and never used. Files are written under a
  temporary name and only renamed into place once complete and verified.
- Nothing downloaded is ever run: the GPU libraries are DLLs from NVIDIA's package, the models are data.
- IT can block all of it (Downloads policy) and supply the files from a share instead (GpuSource,
  ModelSource policies), or pre-stage them with:  TalkToMe.exe --prepare-offline <folder>

Checking whether the files are there costs a few file lookups at start, nothing while you dictate.
"""
from __future__ import annotations

import hashlib
import json
import logging
import os
import shutil
import sys
import time
import urllib.error
import urllib.request
import zipfile
from pathlib import Path

log = logging.getLogger("TalkToMe")
_HERE = Path(getattr(sys, "_MEIPASS", Path(__file__).resolve().parent))
_PINS_PATHS = [_HERE / "components.json", _HERE / "packaging" / "components.json"]
CHUNK = 1 << 20


def pins() -> dict:
    for p in _PINS_PATHS:
        if p.is_file():
            return json.loads(p.read_text(encoding="utf-8"))
    raise FileNotFoundError("components.json is missing")


def gpu_dll_names() -> list[str]:
    return sorted(Path(d).name for w in pins()["gpu"]["wheels"] for d in w["dlls"])


def gpu_ready(folder: Path) -> bool:
    """True if every pinned GPU library is in the folder (file lookups only; checked once at start)."""
    try:
        return folder.is_dir() and all((folder / n).is_file() for n in gpu_dll_names())
    except Exception:
        return False


def is_pinned_model(name: str) -> bool:
    try:
        return name in pins()["models"]
    except Exception:
        return False


# ------------------------------------------------------------------------------------- downloading
class _HttpsOnly(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        if not newurl.lower().startswith("https://"):
            raise urllib.error.URLError(f"refused a redirect away from HTTPS: {newurl}")
        return super().redirect_request(req, fp, code, msg, headers, newurl)


# Uses the Windows proxy settings and Windows' trusted certificates (so company TLS inspection works).
_OPENER = urllib.request.build_opener(_HttpsOnly())


def _download(url: str, dest: Path, size: int, sha256: str, progress=None) -> None:
    """Downloads url to dest, checking size and SHA-256. Raises (and leaves nothing behind) on mismatch."""
    if not url.lower().startswith("https://"):
        raise ValueError(f"not an https:// address: {url}")
    part = dest.with_name(dest.name + ".part")
    h = hashlib.sha256()
    got = 0
    try:
        req = urllib.request.Request(url, headers={"User-Agent": "TalkToMe"})
        with _OPENER.open(req, timeout=60) as r, open(part, "wb") as f:
            while chunk := r.read(CHUNK):
                got += len(chunk)
                if got > size:
                    raise ValueError(f"{dest.name}: bigger than expected")
                h.update(chunk)
                f.write(chunk)
                if progress:
                    progress(len(chunk))
        if got != size or h.hexdigest() != sha256:
            raise ValueError(f"{dest.name} doesn't match its pinned SHA-256; deleted, not used")
        os.replace(part, dest)
    finally:
        part.unlink(missing_ok=True)


def _sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        while chunk := f.read(CHUNK):
            h.update(chunk)
    return h.hexdigest()


class _Progress:
    """Turns byte counts into at most one status message per second."""

    def __init__(self, what: str, total: int, status) -> None:
        self.what, self.total, self.status, self.done, self.last = what, total, status, 0, 0.0

    def __call__(self, n: int) -> None:
        self.done += n
        now = time.monotonic()
        if self.status and now - self.last >= 1:
            self.last = now
            self.status(f"{self.what}: {self.done // 1_000_000:,} of {self.total // 1_000_000:,} MB (one time only)")


def _replace_dir(tmp: Path, dest: Path) -> None:
    shutil.rmtree(dest, ignore_errors=True)
    tmp.rename(dest)


# ---------------------------------------------------------------------------------- GPU libraries
def install_gpu(dest: Path, source: str = "", allow_download: bool = True, status=None) -> None:
    """Puts the pinned NVIDIA DLLs into dest: copied from `source` (a folder, e.g. the GpuSource policy)
    or downloaded from NVIDIA's PyPI packages. Every DLL is checked against its pinned SHA-256."""
    gpu = pins()["gpu"]
    want = {Path(d).name: info for w in gpu["wheels"] for d, info in w["dlls"].items()}
    dest.parent.mkdir(parents=True, exist_ok=True)
    tmp = dest.with_name(dest.name + ".installing")
    shutil.rmtree(tmp, ignore_errors=True)
    tmp.mkdir()
    try:
        if source and all((Path(source) / n).is_file() for n in want):
            if status:
                status("Copying the GPU libraries...")
            for n, info in want.items():
                shutil.copyfile(Path(source) / n, tmp / n)
                if _sha256_file(tmp / n) != info["sha256"]:
                    raise ValueError(f"{n} in {source} doesn't match its pinned SHA-256")
            log.info("Copied and verified the GPU libraries from %s", source)
        else:
            if not allow_download:
                raise PermissionError("the GPU libraries aren't installed and downloads are turned off by IT policy")
            progress = _Progress("Downloading GPU speed-up", sum(w["size"] for w in gpu["wheels"]), status)
            for w in gpu["wheels"]:
                whl = tmp / Path(w["url"]).name
                log.info("Downloading %s %s from %s", w["package"], w["version"], w["url"])
                _download(w["url"], whl, w["size"], w["sha256"], progress)
                with zipfile.ZipFile(whl) as z:
                    for member, info in w["dlls"].items():
                        out = tmp / Path(member).name
                        with z.open(member) as src, open(out, "wb") as f:
                            shutil.copyfileobj(src, f, CHUNK)
                        if _sha256_file(out) != info["sha256"]:
                            raise ValueError(f"{out.name} doesn't match its pinned SHA-256")
                whl.unlink()
            log.info("Downloaded and verified %s into %s", gpu["name"], dest)
        _replace_dir(tmp, dest)
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


# ---------------------------------------------------------------------------------- speech models
def verify_model(folder: Path, name: str) -> bool:
    """True if the folder holds exactly the pinned files for this model (reads every byte; ~1 s per GB)."""
    m = pins()["models"].get(name)
    if not m:
        return False
    for fn, info in m["files"].items():
        p = folder / fn
        if not p.is_file() or p.stat().st_size != info["size"] or _sha256_file(p) != info["sha256"]:
            log.warning("Model %s: %s is missing or doesn't match its pinned SHA-256", name, fn)
            return False
    return True


def download_model(name: str, dest: Path, status=None) -> None:
    """Downloads one pinned model from huggingface.co into dest, verifying every file."""
    m = pins()["models"].get(name)
    if not m:
        raise PermissionError(f"speech model {name} isn't on the app's list of approved downloads")
    tmp = dest.with_name(dest.name + ".downloading")
    shutil.rmtree(tmp, ignore_errors=True)
    tmp.mkdir(parents=True)
    try:
        progress = _Progress(f"Downloading speech model {name}", sum(f["size"] for f in m["files"].values()), status)
        log.info("Downloading model %s from huggingface.co/%s at commit %s", name, m["repo"], m["revision"])
        for fn, info in m["files"].items():
            url = f"https://huggingface.co/{m['repo']}/resolve/{m['revision']}/{fn}"
            _download(url, tmp / fn, info["size"], info["sha256"], progress)
        _replace_dir(tmp, dest)
        log.info("Model %s downloaded and verified", name)
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


# ------------------------------------------------------------------------------------ offline staging
def prepare_offline(folder: Path, models: list[str] | None = None, gpu: bool = True, status=print) -> None:
    """Fills `folder` with everything for an offline install: cuda\\ (GPU libraries) and models\\<name>.
    Put the folder's contents next to TalkToMe-Setup.exe, or point the GpuSource / ModelSource policies
    at folder\\cuda and folder\\models."""
    folder.mkdir(parents=True, exist_ok=True)
    if gpu:
        if gpu_ready(folder / "cuda"):
            status("GPU libraries already there.")
        else:
            install_gpu(folder / "cuda", status=status)
    for name in models if models is not None else list(pins()["models"]):
        dest = folder / "models" / name
        if dest.is_dir() and verify_model(dest, name):
            status(f"{name} already there and verified.")
        else:
            download_model(name, dest, status=status)
    status(f"Ready: {folder}")


def main(argv: list[str]) -> int:
    """TalkToMe.exe --prepare-offline <folder> [--no-gpu] [--no-models | --models large-v3-turbo,small.en]
    Progress and the result go to <folder>\\prepare-offline.log (the app has no console window)."""
    import argparse
    ap = argparse.ArgumentParser(prog="TalkToMe.exe --prepare-offline")
    ap.add_argument("folder")
    ap.add_argument("--no-gpu", action="store_true", help="leave out the NVIDIA GPU libraries")
    ap.add_argument("--no-models", action="store_true", help="leave out the speech models")
    ap.add_argument("--models", default="", help="comma-separated model names (default: all approved models)")
    a = ap.parse_args(argv)
    folder = Path(a.folder)
    folder.mkdir(parents=True, exist_ok=True)
    logfile = folder / "prepare-offline.log"

    def status(text: str) -> None:
        line = time.strftime("%Y-%m-%d %H:%M:%S ") + text
        if sys.stdout:
            print(line, flush=True)
        with open(logfile, "a", encoding="utf-8") as f:
            f.write(line + "\n")

    models = [] if a.no_models else ([m.strip() for m in a.models.split(",") if m.strip()] or None)
    try:
        prepare_offline(folder, models, gpu=not a.no_gpu, status=status)
    except Exception as e:
        status(f"FAILED: {e}")
        return 1
    return 0


if __name__ == "__main__":
    logging.basicConfig(level=logging.INFO, format="%(message)s")
    sys.exit(main(sys.argv[1:]))

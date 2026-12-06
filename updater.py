"""Self-update for Talk To Me, from the GitHub repo's latest release.

How it works:
1. While the app runs, check() reads the VERSION file attached to the latest release. That is a
   plain download from github.com (no API, so no rate limits) and costs nothing while you dictate.
2. If it's newer, download() fetches TalkToMe.zip and unpacks it into the "update" folder.
3. The next time Talk To Me starts (or right away, from the tray), apply_staged() runs before any
   heavy imports: it copies the new files over the old ones, keeps config.json and the logs,
   runs pip only if requirements changed, and keeps the old files in "previous-version".
   If anything fails, the old files are put back and the app starts as before.

The packaged app (TalkToMe.exe, installed by TalkToMe-Setup.exe) updates differently: download()
fetches TalkToMe-Update.exe (the same installer without the GPU libraries), checks it against
SHA256SUMS.txt, and apply_staged() runs it silently once the app is idle. No pip, no PowerShell.

IT can point updates somewhere else (an https:// URL or a folder/UNC path holding VERSION,
SHA256SUMS.txt and TalkToMe-Update.exe) with the UpdateSource policy, or turn them off.
"""
from __future__ import annotations

import ctypes
import hashlib
import logging
import os
import shutil
import subprocess
import sys
import time
import urllib.request
import zipfile
from pathlib import Path

REPO = "matmaterablocks/talk-to-me"
FROZEN = bool(getattr(sys, "frozen", False))
APP_DIR = Path(sys.executable).resolve().parent if FROZEN else Path(__file__).resolve().parent
DATA_DIR = Path(os.environ.get("LOCALAPPDATA") or Path.home()) / "TalkToMe" if FROZEN else APP_DIR
INSTALLER = "TalkToMe-Update.exe"        # packaged app: the update installer attached to each release
STAGE = DATA_DIR / "update"              # downloaded, not installed yet
READY = STAGE / ".ready"                 # holds the staged version; written last
BACKUP = APP_DIR / "previous-version"
KEEP = {"config.json", "words.txt", "fixes.txt", "talktome.log", "install.log"}   # never replaced by an update
NO_WINDOW = 0x08000000                   # CREATE_NO_WINDOW
log = logging.getLogger("TalkToMe")


def _ver(s: str) -> tuple:
    try:
        return tuple(int(p) for p in s.strip().lstrip("vV").split("."))
    except ValueError:
        return (0,)


def current_version() -> str:
    try:
        return (Path(getattr(sys, "_MEIPASS", APP_DIR)) / "VERSION").read_text(encoding="utf-8").strip()
    except OSError:
        return "0"


def staged_version() -> str | None:
    try:
        return READY.read_text(encoding="utf-8").strip() or None
    except OSError:
        return None


def _open(name: str, repo: str, timeout: float, source: str = ""):
    """Opens a release file: from GitHub, or from the UpdateSource policy (a URL or a folder)."""
    if source and not source.lower().startswith(("https://", "http://")):
        return open(Path(source) / name, "rb")
    base = source.rstrip("/") if source else f"https://github.com/{repo or REPO}/releases/latest/download"
    req = urllib.request.Request(f"{base}/{name}", headers={"User-Agent": "TalkToMe-updater"})
    return urllib.request.urlopen(req, timeout=timeout)  # uses the Windows proxy settings


def check(repo: str = "", source: str = "") -> str | None:
    """The latest release's version if it's newer than this install, else None. Raises if offline."""
    with _open("VERSION", repo, 15, source) as r:
        latest = r.read(64).decode("utf-8", "replace").strip()
    return latest if _ver(latest) > _ver(current_version()) else None


def _expected_sha256(name: str, repo: str, source: str) -> str:
    """The SHA-256 that the release's SHA256SUMS.txt lists for this file. Raises if it isn't listed."""
    with _open("SHA256SUMS.txt", repo, 15, source) as r:
        sums = r.read(1 << 16).decode("utf-8", "replace")
    want = next((ln.split()[0].lower() for ln in sums.splitlines()
                 if len(ln.split()) == 2 and ln.split()[1].lstrip("*") == name), None)
    if not want:
        raise ValueError(f"SHA256SUMS.txt doesn't list {name}")
    return want


def _download_installer(repo: str, source: str) -> str:
    """Packaged app: fetches TalkToMe-Update.exe and checks its SHA-256 against SHA256SUMS.txt."""
    want = _expected_sha256(INSTALLER, repo, source)
    with _open("VERSION", repo, 15, source) as r:
        version = r.read(64).decode("utf-8", "replace").strip()
    shutil.rmtree(STAGE, ignore_errors=True)
    STAGE.mkdir(parents=True, exist_ok=True)
    exe = STAGE / INSTALLER
    h = hashlib.sha256()
    with _open(INSTALLER, repo, 120, source) as r, open(exe, "wb") as f:
        while chunk := r.read(1 << 20):
            h.update(chunk)
            f.write(chunk)
    if h.hexdigest() != want:
        shutil.rmtree(STAGE, ignore_errors=True)
        raise ValueError(f"{INSTALLER} doesn't match SHA256SUMS.txt; not installing it")
    READY.write_text(version, encoding="utf-8")
    log.info("Update %s downloaded and verified; it installs when Talk To Me next starts.", version)
    return version


def download(repo: str = "", source: str = "") -> str:
    """Downloads the latest version into the update folder. Returns its version."""
    if FROZEN:
        return _download_installer(repo, source)
    tmp_zip = APP_DIR / "update-download.zip"
    tmp_dir = APP_DIR / "update-unpacking"
    shutil.rmtree(tmp_dir, ignore_errors=True)
    try:
        want = _expected_sha256("TalkToMe.zip", repo, source)  # every release since 1.0.10 lists it
        h = hashlib.sha256()
        with _open("TalkToMe.zip", repo, 60, source) as r, open(tmp_zip, "wb") as f:
            while chunk := r.read(1 << 20):
                h.update(chunk)
                f.write(chunk)
        if h.hexdigest() != want:
            raise ValueError("TalkToMe.zip doesn't match SHA256SUMS.txt; not installing it")
        with zipfile.ZipFile(tmp_zip) as z:
            for name in z.namelist():  # refuse paths that would land outside the folder
                if name.startswith(("/", "\\")) or ".." in Path(name).parts:
                    raise ValueError(f"unsafe path in update zip: {name}")
            z.extractall(tmp_dir)
        root = next((p.parent for p in tmp_dir.rglob("talktome.py")), None)
        if root is None or not (root / "VERSION").exists():
            raise ValueError("update zip has no talktome.py or VERSION")
        version = (root / "VERSION").read_text(encoding="utf-8").strip()
        shutil.rmtree(STAGE, ignore_errors=True)
        shutil.move(str(root), str(STAGE))
        READY.write_text(version, encoding="utf-8")
        log.info("Update %s downloaded; it installs when Talk To Me next starts.", version)
        return version
    finally:
        tmp_zip.unlink(missing_ok=True)
        shutil.rmtree(tmp_dir, ignore_errors=True)


# ---------------------------------------------------------------------------------------- install
def _wait_for_old_copy(mutex_name: str, quit_event_name: str, seconds: float = 8) -> bool:
    """Asks a running copy to close (same signal as opening the app twice) and waits until it has,
    so its files and DLLs are free. True when no other copy is running."""
    k32 = ctypes.WinDLL("kernel32", use_last_error=True)
    k32.OpenMutexW.restype = k32.OpenEventW.restype = ctypes.c_void_p
    k32.OpenMutexW.argtypes = k32.OpenEventW.argtypes = [ctypes.c_uint32, ctypes.c_int, ctypes.c_wchar_p]
    k32.SetEvent.argtypes = k32.CloseHandle.argtypes = [ctypes.c_void_p]
    end = time.time() + seconds
    while time.time() < end:
        h = k32.OpenMutexW(0x00100000, False, mutex_name)  # SYNCHRONIZE
        if not h:
            return True
        k32.CloseHandle(h)
        ev = k32.OpenEventW(0x0002, False, quit_event_name)  # EVENT_MODIFY_STATE
        if ev:
            k32.SetEvent(ev)
            k32.CloseHandle(ev)
        time.sleep(0.25)
    return False


def _files(root: Path) -> list[Path]:
    return [p.relative_to(root) for p in root.rglob("*")
            if p.is_file() and p.name not in KEEP and p.name != READY.name and "__pycache__" not in p.parts]


def _pip(req: str) -> bool:
    py = Path(sys.executable).with_name("python.exe")  # the app runs under pythonw.exe
    r = subprocess.run([str(py if py.exists() else sys.executable), "-m", "pip", "install", "-q",
                        "--disable-pip-version-check", "-r", str(APP_DIR / req)],
                       capture_output=True, text=True, creationflags=NO_WINDOW, timeout=1800)
    if r.returncode != 0:
        log.error("pip install -r %s failed:\n%s", req, (r.stdout + r.stderr)[-3000:])
    return r.returncode == 0


def apply_staged(mutex_name: str, quit_event_name: str) -> bool:
    """Installs a downloaded update. True if the new version is now in place (the caller restarts)."""
    version = staged_version()
    if not version:
        return False
    if _ver(version) <= _ver(current_version()):
        log.info("Skipping downloaded update %s: %s is already installed.", version, current_version())
        shutil.rmtree(STAGE, ignore_errors=True)
        return False
    if FROZEN:
        return _run_installer(version)
    if not _wait_for_old_copy(mutex_name, quit_event_name):
        log.warning("Another copy of Talk To Me is still running; installing the update next time.")
        return False
    log.info("Installing update %s (was %s).", version, current_version())
    files = _files(STAGE)
    changed_req = {r for r in ("requirements.txt", "requirements-gpu.txt")
                   if (STAGE / r).exists() and (not (APP_DIR / r).exists()
                                                or (STAGE / r).read_bytes() != (APP_DIR / r).read_bytes())}
    shutil.rmtree(BACKUP, ignore_errors=True)
    backed_up: list[Path] = []
    try:
        for rel in files:
            src, dst = STAGE / rel, APP_DIR / rel
            if dst.exists():
                (BACKUP / rel).parent.mkdir(parents=True, exist_ok=True)
                shutil.copy2(dst, BACKUP / rel)
                backed_up.append(rel)
            dst.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(src, dst)
        if "requirements.txt" in changed_req and not _pip("requirements.txt"):
            raise RuntimeError("new packages did not install")
        gpu_installed = any((Path(p) / "nvidia").is_dir() for p in sys.path if p.endswith("site-packages"))
        if "requirements-gpu.txt" in changed_req and gpu_installed and not _pip("requirements-gpu.txt"):
            raise RuntimeError("new GPU packages did not install")
    except Exception:
        log.exception("Update %s failed; putting the previous version back.", version)
        for rel in files:  # new files that had no old copy are removed, the rest restored
            try:
                if rel in backed_up:
                    shutil.copy2(BACKUP / rel, APP_DIR / rel)
                else:
                    (APP_DIR / rel).unlink(missing_ok=True)
            except OSError:
                log.exception("Could not restore %s", rel)
        shutil.rmtree(STAGE, ignore_errors=True)  # don't retry the same broken update on every start
        return False
    shutil.rmtree(STAGE, ignore_errors=True)
    log.info("Updated to %s. The previous files are in %s.", version, BACKUP)
    return True


_installer_started = False


def _run_installer(version: str) -> bool:
    """Packaged app: starts the verified update installer silently. It closes this app, replaces the
    program files (settings and models in %LOCALAPPDATA%\\TalkToMe are untouched) and starts the new version."""
    global _installer_started
    exe = STAGE / INSTALLER
    READY.unlink(missing_ok=True)  # one try per download, so a failing installer can't loop
    if not exe.is_file():
        return False
    log.info("Installing update %s (was %s) with %s.", version, current_version(), exe)
    subprocess.Popen([str(exe), "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/LAUNCH",
                      f"/LOG={DATA_DIR / 'update-install.log'}"], cwd=str(STAGE), close_fds=True,
                     creationflags=0x00000008 | 0x00000200)
    _installer_started = True
    return True


def cleanup() -> None:
    """Removes an update installer that has already run."""
    if FROZEN and not READY.exists():
        shutil.rmtree(STAGE, ignore_errors=True)


def relaunch() -> None:
    """Starts a fresh copy of the app, detached from this one (or, for the packaged app with an update
    waiting, the update installer, which starts the app when it's done)."""
    flags = 0x00000008 | 0x00000200  # DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP
    if FROZEN:
        if _installer_started:
            return
        version = staged_version()
        if version and _ver(version) > _ver(current_version()) and _run_installer(version):
            return
        subprocess.Popen([sys.executable], cwd=str(APP_DIR), close_fds=True, creationflags=flags)
        return
    subprocess.Popen([sys.executable, str(APP_DIR / "talktome.py")], cwd=str(APP_DIR), close_fds=True,
                     creationflags=flags)

"""Talk To Me 2.0: moves a script install (the older TalkToMe.zip way, %USERPROFILE%\\TalkToMe) to the new app.

Talk To Me 2.0 is a new, much faster app (one small TalkToMe.exe instead of Python). Script installs update by
replacing their files with TalkToMe.zip, so this file is what their last update brings: it downloads the new
installer, checks it against the release's SHA256SUMS.txt, and runs it silently. The installer puts the app in
%LOCALAPPDATA%\\Programs\\TalkToMe, swaps the Talk To Me shortcuts over to it and starts it, and the new app
brings over the settings, word list and fixes from this folder. Nothing here is deleted.
"""
import ctypes
import hashlib
import os
import subprocess
import sys
import time
import urllib.request
from pathlib import Path

APP_DIR = Path(__file__).resolve().parent
LOG = APP_DIR / "talktome.log"
BASE = "https://github.com/matmaterablocks/talk-to-me/releases/latest/download/"
SETUP = "TalkToMe-Setup.exe"
NEW_EXE = Path(os.environ.get("LOCALAPPDATA") or Path.home()) / "Programs" / "TalkToMe" / "TalkToMe.exe"
MARKER = APP_DIR / "moved-to-new-app.txt"


def log(msg: str) -> None:
    try:
        with open(LOG, "a", encoding="utf-8") as f:
            f.write(f"{time.strftime('%Y-%m-%d %H:%M:%S')} INFO {msg}\n")
    except OSError:
        pass


def fetch(name: str, timeout: float = 60):
    req = urllib.request.Request(BASE + name, headers={"User-Agent": "TalkToMe-handover"})
    return urllib.request.urlopen(req, timeout=timeout)


def start_new_app() -> None:
    subprocess.Popen([str(NEW_EXE)], cwd=str(NEW_EXE.parent), close_fds=True,
                     creationflags=0x00000008 | 0x00000200)  # DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP


def shortcut_exists(folder_id: int) -> bool:
    buf = ctypes.create_unicode_buffer(260)
    if ctypes.windll.shell32.SHGetFolderPathW(None, folder_id, None, 0, buf) != 0:
        return False
    return (Path(buf.value) / "Talk To Me.lnk").exists()


def move_over() -> None:
    with fetch("SHA256SUMS.txt", 20) as r:
        sums = r.read().decode("utf-8", "replace")
    want = next((line.split()[0].lower() for line in sums.splitlines()
                 if len(line.split()) == 2 and line.split()[1].lstrip("*") == SETUP), None)
    if not want:
        raise RuntimeError(f"SHA256SUMS.txt doesn't list {SETUP}")
    folder = APP_DIR / "update-download"
    folder.mkdir(exist_ok=True)
    exe = folder / SETUP
    h = hashlib.sha256()
    with fetch(SETUP) as r, open(exe, "wb") as f:
        while chunk := r.read(1 << 20):
            h.update(chunk)
            f.write(chunk)
    if h.hexdigest() != want:
        exe.unlink(missing_ok=True)
        raise RuntimeError(f"{SETUP} doesn't match SHA256SUMS.txt; not running it")
    # Keep the shortcuts people had: the installer replaces the old ones (same names) with ones for the new app.
    tasks = [t for t, folder_id in (("startup", 7), ("desktopicon", 0x10)) if shortcut_exists(folder_id)]
    log(f"Moving to the new Talk To Me app with {exe} (tasks: {','.join(tasks) or 'none'}).")
    r = subprocess.run([str(exe), "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/LAUNCH",
                        f"/TASKS={','.join(tasks)}", f"/LOG={APP_DIR / 'install-new-app.log'}"], timeout=600)
    if r.returncode != 0:
        raise RuntimeError(f"the installer stopped with code {r.returncode}")
    MARKER.write_text(f"Talk To Me now runs from {NEW_EXE}. This folder isn't used any more.\n", encoding="utf-8")
    exe.unlink(missing_ok=True)
    log("Moved to the new Talk To Me app.")


def main() -> None:
    if MARKER.exists() and NEW_EXE.exists():
        start_new_app()  # an old shortcut that was missed: open the new app instead
        return
    try:
        move_over()
    except Exception as e:  # noqa: BLE001
        log(f"Couldn't move to the new Talk To Me app: {e}")
        ctypes.windll.user32.MessageBoxW(
            None,
            "Talk To Me has a new, faster version, but it couldn't install itself:\n\n"
            f"{e}\n\nDownload it from https://github.com/matmaterablocks/talk-to-me/releases/latest "
            "(TalkToMe-Setup.exe). Your settings and word list come along.",
            "Talk To Me", 0x40)


if __name__ == "__main__":
    main()
    sys.exit(0)

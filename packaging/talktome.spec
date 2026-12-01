# PyInstaller recipe for TalkToMe.exe. Build from the repo root:
#   pyinstaller packaging/talktome.spec --noconfirm
# Output: dist/TalkToMe/ (TalkToMe.exe plus an _internal folder). A folder build, not one-file, so the
# app starts quickly and nothing is unpacked into %TEMP% at each launch. The NVIDIA GPU libraries are not
# bundled here; the installer adds them in a separate "cuda" folder (see installer.iss).
from PyInstaller.utils.hooks import collect_data_files, collect_dynamic_libs

root = SPECPATH + "/.."

a = Analysis(
    [root + "/talktome.py"],
    pathex=[root],
    binaries=collect_dynamic_libs("ctranslate2"),
    datas=[(root + "/VERSION", "."), (root + "/talktome.ico", ".")]
          + collect_data_files("faster_whisper") + collect_data_files("anthropic"),
    hiddenimports=["updater", "read_aloud_scripts", "pystray._win32", "keyboard._winkeyboard", "winreg"],
    excludes=["nvidia", "torch", "matplotlib", "IPython", "pytest"],
    noarchive=False,
)
pyz = PYZ(a.pure)
exe = EXE(
    pyz, a.scripts, [],
    exclude_binaries=True,
    name="TalkToMe",
    icon=root + "/talktome.ico",
    console=False,          # a tray app: no console window
    upx=False,              # UPX-packed files look suspicious to antivirus tools
    version=SPECPATH + "/version_info.txt",
)
coll = COLLECT(exe, a.binaries, a.datas, strip=False, upx=False, name="TalkToMe")

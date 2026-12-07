"""Writes packaging/version_info.txt (the Details tab of TalkToMe.exe's Properties) from VERSION."""
# FileDescription is the name Windows shows for the app (microphone privacy list, Task Manager).
from pathlib import Path

here = Path(__file__).resolve().parent
v = (here.parent / "VERSION").read_text(encoding="utf-8").strip()
nums = (tuple(int(p) for p in v.split(".")) + (0, 0, 0, 0))[:4]
(here / "version_info.txt").write_text(f"""VSVersionInfo(
  ffi=FixedFileInfo(filevers={nums}, prodvers={nums}, mask=0x3f, flags=0x0, OS=0x40004, fileType=0x1,
                    subtype=0x0, date=(0, 0)),
  kids=[
    StringFileInfo([StringTable('040904B0', [
      StringStruct('CompanyName', 'Talk To Me'),
      StringStruct('FileDescription', 'Talk To Me'),
      StringStruct('FileVersion', '{v}'),
      StringStruct('InternalName', 'TalkToMe'),
      StringStruct('OriginalFilename', 'TalkToMe.exe'),
      StringStruct('ProductName', 'Talk To Me'),
      StringStruct('ProductVersion', '{v}'),
      StringStruct('Comments', 'https://github.com/matmaterablocks/talk-to-me')])]),
    VarFileInfo([VarStruct('Translation', [1033, 1200])])
  ]
)
""", encoding="utf-8")
print("version_info.txt for", v)

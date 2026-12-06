#!/usr/bin/env bash
# Builds TalkToMe.exe (the script-install launcher) with MinGW-w64.
#   Linux:   sudo apt-get install gcc-mingw-w64-x86-64 binutils-mingw-w64-x86-64; packaging/launcher/build.sh
#   Windows: from Git Bash with MinGW's gcc/windres on PATH (CC=gcc WINDRES=windres packaging/launcher/build.sh)
# Output: packaging/launcher/TalkToMe.exe (about 50 KB, no dependencies beyond Windows itself).
set -euo pipefail
cd "$(dirname "$0")"
CC="${CC:-x86_64-w64-mingw32-gcc}"
WINDRES="${WINDRES:-x86_64-w64-mingw32-windres}"
v="$(tr -d '[:space:]' < ../../VERSION)"
IFS=. read -r a b c <<< "$v"
"$WINDRES" -DVER_A="${a:-0}" -DVER_B="${b:-0}" -DVER_C="${c:-0}" -DVER_STR="\\\"$v\\\"" launcher.rc -O coff -o launcher.res
"$CC" -O2 -s -municode -mwindows -static -Wall -Wextra -o TalkToMe.exe launcher.c launcher.res -lshell32
rm -f launcher.res
ls -l TalkToMe.exe

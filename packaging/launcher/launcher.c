/* TalkToMe.exe for script installs: runs talktome.py inside this process, with the venv's Python.
 *
 * Why it exists: venv\Scripts\pythonw.exe only starts the base Python's pythonw.exe, so Windows saw
 * "Python" using the microphone (Settings > Privacy > Microphone, the mic-in-use icon, Task Manager).
 * This file loads python3XY.dll straight into a process called TalkToMe.exe, with Talk To Me's name,
 * icon and version, so Windows shows "Talk To Me" instead. It's also one process instead of two.
 *
 * It lives in venv\Scripts\ next to python.exe, so Python finds venv\pyvenv.cfg on its own and uses
 * the venv's packages, exactly as venv\Scripts\pythonw.exe would. Arguments pass straight through to
 * Python; with none, it runs talktome.py two folders up (the install folder).
 * If Python can't be loaded, it falls back to venv\Scripts\pythonw.exe so the app still starts.
 *
 * Build (MinGW): see build.sh. Plain Win32 + Python's stable Py_Main entry point; no other code. */
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <shellapi.h>
#include <stdlib.h>
#include <wchar.h>

typedef int (*py_main_fn)(int, wchar_t **);

static void dirname_inplace(wchar_t *p) {
    wchar_t *s = wcsrchr(p, L'\\');
    if (s) *s = 0;
}

static void trim(wchar_t *s) {
    size_t n = wcslen(s);
    while (n && (s[n - 1] == L' ' || s[n - 1] == L'\t' || s[n - 1] == L'\r' || s[n - 1] == L'\n')) s[--n] = 0;
    size_t i = 0;
    while (s[i] == L' ' || s[i] == L'\t') i++;
    if (i) memmove(s, s + i, (wcslen(s + i) + 1) * sizeof(wchar_t));
}

/* Reads "home" and the major.minor version from pyvenv.cfg (UTF-8). */
static int read_cfg(const wchar_t *cfg, wchar_t *home, size_t home_n, int *major, int *minor) {
    HANDLE f = CreateFileW(cfg, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
    if (f == INVALID_HANDLE_VALUE) return 0;
    char buf[8192];
    DWORD got = 0;
    BOOL ok = ReadFile(f, buf, sizeof(buf) - 1, &got, NULL);
    CloseHandle(f);
    if (!ok) return 0;
    buf[got] = 0;
    home[0] = 0;
    char *start = buf;
    if ((unsigned char)buf[0] == 0xEF && (unsigned char)buf[1] == 0xBB && (unsigned char)buf[2] == 0xBF) start += 3;
    *major = *minor = 0;
    for (char *line = start; line && *line;) {
        char *next = strchr(line, '\n');
        if (next) *next++ = 0;
        char *eq = strchr(line, '=');
        if (eq) {
            *eq = 0;
            wchar_t key[64], val[MAX_PATH * 2];
            if (MultiByteToWideChar(CP_UTF8, 0, line, -1, key, 64) &&
                MultiByteToWideChar(CP_UTF8, 0, eq + 1, -1, val, MAX_PATH * 2)) {
                trim(key);
                trim(val);
                if (!_wcsicmp(key, L"home")) {
                    wcsncpy(home, val, home_n - 1);
                    home[home_n - 1] = 0;
                } else if ((!_wcsicmp(key, L"version") || !_wcsicmp(key, L"version_info")) && !*major) {
                    swscanf(val, L"%d.%d", major, minor);
                }
            }
        }
        line = next;
    }
    return home[0] && *major == 3 && *minor > 0;
}

/* Starts venv\Scripts\pythonw.exe with the same arguments, for when Python can't be loaded here. */
static int fallback(const wchar_t *exe_dir) {
    wchar_t pyw[MAX_PATH * 2];
    _snwprintf(pyw, MAX_PATH * 2, L"%ls\\pythonw.exe", exe_dir);
    pyw[MAX_PATH * 2 - 1] = 0;
    const wchar_t *cmd = GetCommandLineW();  /* skip our own (possibly quoted) program name */
    if (*cmd == L'"') { cmd++; while (*cmd && *cmd != L'"') cmd++; if (*cmd) cmd++; }
    else { while (*cmd && *cmd != L' ' && *cmd != L'\t') cmd++; }
    size_t n = wcslen(pyw) + wcslen(cmd) + 4;
    wchar_t *line = (wchar_t *)calloc(n, sizeof(wchar_t));
    if (!line) return 1;
    _snwprintf(line, n, L"\"%ls\"%ls", pyw, cmd);
    /* Tells talktome.py not to hand itself back to this launcher (it would only fail again). */
    SetEnvironmentVariableW(L"TALKTOME_NO_LAUNCHER", L"1");
    STARTUPINFOW si;
    ZeroMemory(&si, sizeof(si));
    si.cb = sizeof(si);
    PROCESS_INFORMATION pi;
    if (!CreateProcessW(pyw, line, NULL, NULL, FALSE, 0, NULL, NULL, &si, &pi)) {
        MessageBoxW(NULL, L"Talk To Me couldn't start Python. Run Install Talk To Me again to repair it.",
                    L"Talk To Me", MB_OK | MB_ICONERROR);
        return 1;
    }
    CloseHandle(pi.hThread);
    WaitForSingleObject(pi.hProcess, INFINITE);
    DWORD rc = 1;
    GetExitCodeProcess(pi.hProcess, &rc);
    CloseHandle(pi.hProcess);
    return (int)rc;
}

int WINAPI wWinMain(HINSTANCE inst, HINSTANCE prev, PWSTR cmdline, int show) {
    (void)inst; (void)prev; (void)cmdline; (void)show;
    wchar_t exe[MAX_PATH * 2], exe_dir[MAX_PATH * 2], cfg[MAX_PATH * 2], home[MAX_PATH * 2], dll[MAX_PATH * 2];
    DWORD n = GetModuleFileNameW(NULL, exe, MAX_PATH * 2);
    if (!n || n >= MAX_PATH * 2) return 1;
    wcscpy(exe_dir, exe);
    dirname_inplace(exe_dir);                       /* ...\TalkToMe\venv\Scripts */

    /* pyvenv.cfg sits one folder up (venv\) or, for an unusual layout, next to the exe. */
    int major = 0, minor = 0, found = 0;
    _snwprintf(cfg, MAX_PATH * 2, L"%ls\\..\\pyvenv.cfg", exe_dir);
    found = read_cfg(cfg, home, MAX_PATH * 2, &major, &minor);
    if (!found) {
        _snwprintf(cfg, MAX_PATH * 2, L"%ls\\pyvenv.cfg", exe_dir);
        found = read_cfg(cfg, home, MAX_PATH * 2, &major, &minor);
    }
    if (!found) return fallback(exe_dir);

    /* An inherited launcher variable would make Python report the wrong program as sys.executable. */
    SetEnvironmentVariableW(L"__PYVENV_LAUNCHER__", NULL);

    _snwprintf(dll, MAX_PATH * 2, L"%ls\\python%d%d.dll", home, major, minor);
    /* ALTERED_SEARCH_PATH: python3XY.dll's own folder is searched for vcruntime140.dll and friends. */
    HMODULE py = LoadLibraryExW(dll, NULL, LOAD_WITH_ALTERED_SEARCH_PATH);
    if (!py) return fallback(exe_dir);
    py_main_fn py_main = (py_main_fn)(void *)GetProcAddress(py, "Py_Main");
    if (!py_main) return fallback(exe_dir);

    /* Python's C runtime keeps its own copy of the environment; clear the variable there too. */
    HMODULE ucrt = GetModuleHandleW(L"ucrtbase.dll");
    if (ucrt) {
        typedef int (*wputenv_fn)(const wchar_t *);
        wputenv_fn wputenv = (wputenv_fn)(void *)GetProcAddress(ucrt, "_wputenv");
        if (wputenv) wputenv(L"__PYVENV_LAUNCHER__=");
    }

    int argc = 0;
    wchar_t **argv = CommandLineToArgvW(GetCommandLineW(), &argc);
    if (!argv) return 1;
    wchar_t script[MAX_PATH * 2];
    wchar_t *args2[3];
    if (argc < 2) {                                 /* no arguments: run the app */
        _snwprintf(script, MAX_PATH * 2, L"%ls\\..\\..\\talktome.py", exe_dir);
        wchar_t full[MAX_PATH * 2];
        if (GetFullPathNameW(script, MAX_PATH * 2, full, NULL)) wcscpy(script, full);
        args2[0] = argv[0];
        args2[1] = script;
        args2[2] = NULL;
        return py_main(2, args2);
    }
    return py_main(argc, argv);
}

// mirage-browser.exe — spawnable launcher for mirage-browser.mjs.
// The ego e2e runner uses child_process.spawn(), which cannot execute .cmd
// shims on Windows, so Phase 1 ships this tiny native forwarder instead.
// Usage: mirage-browser.exe <args...>  ->  node.exe mirage-browser.mjs <args...>
#include <windows.h>
#include <stdio.h>

static int find_node(wchar_t *out, DWORD cap) {
    // 1) PATH
    if (SearchPathW(NULL, L"node.exe", NULL, cap, out, NULL)) return 1;
    // 2) common dev locations on this machine
    static const wchar_t *candidates[] = {
        L"G:\\dev\\node22\\node.exe",
        L"C:\\Program Files\\nodejs\\node.exe",
        L"C:\\Program Files (x86)\\nodejs\\node.exe",
    };
    for (size_t i = 0; i < sizeof(candidates) / sizeof(candidates[0]); i++) {
        if (GetFileAttributesW(candidates[i]) != INVALID_FILE_ATTRIBUTES) {
            wcsncpy_s(out, cap, candidates[i], _TRUNCATE);
            return 1;
        }
    }
    return 0;
}

int wmain(int argc, wchar_t **argv) {
    wchar_t self[MAX_PATH];
    DWORD n = GetModuleFileNameW(NULL, self, MAX_PATH);
    if (n == 0 || n >= MAX_PATH) return 2;
    // Strip "mirage-browser.exe" -> directory of the .mjs next to us.
    wchar_t *slash = wcsrchr(self, L'\\');
    if (!slash) return 2;
    *(slash + 1) = L'\0';
    wchar_t mjs[MAX_PATH];
    _snwprintf_s(mjs, MAX_PATH, _TRUNCATE, L"%smirage-browser.mjs", self);
    if (GetFileAttributesW(mjs) == INVALID_FILE_ATTRIBUTES) {
        fwprintf(stderr, L"mirage-browser: mirage-browser.mjs not found next to the exe\n");
        return 2;
    }

    wchar_t node[MAX_PATH * 2];
    if (!find_node(node, MAX_PATH * 2)) {
        fwprintf(stderr, L"mirage-browser: node.exe not found on PATH\n");
        return 2;
    }

    // Command line: "<node>" "<mjs>" <argv[1..]>
    size_t len = wcslen(node) + wcslen(mjs) + 8;
    for (int i = 1; i < argc; i++) len += wcslen(argv[i]) + 3;
    wchar_t *cmd = (wchar_t *)malloc(len * sizeof(wchar_t));
    if (!cmd) return 2;
    _snwprintf_s(cmd, len, _TRUNCATE, L"\"%s\" \"%s\"", node, mjs);
    for (int i = 1; i < argc; i++) {
        // Quote each arg; escape '"' as '\"' and double a trailing backslash run
        // (CommandLineToArgvW rules). Interior backslashes stay literal.
        wcscat_s(cmd, len, L" \"");
        size_t alen = wcslen(argv[i]);
        size_t trail = 0;
        while (trail < alen && argv[i][alen - 1 - trail] == L'\\') trail++;
        for (size_t j = 0; j < alen; j++) {
            wchar_t ch = argv[i][j];
            if (ch == L'"') wcscat_s(cmd, len, L"\\");
            if (ch == L'\\' && j >= alen - trail) wcscat_s(cmd, len, L"\\");
            wchar_t buf[2] = { ch, L'\0' };
            wcscat_s(cmd, len, buf);
        }
        wcscat_s(cmd, len, L"\"");
    }

    STARTUPINFOW si;
    PROCESS_INFORMATION pi;
    ZeroMemory(&si, sizeof(si));
    si.cb = sizeof(si);
    si.dwFlags = STARTF_USESTDHANDLES;
    si.hStdInput = GetStdHandle(STD_INPUT_HANDLE);
    si.hStdOutput = GetStdHandle(STD_OUTPUT_HANDLE);
    si.hStdError = GetStdHandle(STD_ERROR_HANDLE);
    ZeroMemory(&pi, sizeof(pi));
    if (!CreateProcessW(NULL, cmd, NULL, NULL, TRUE, 0, NULL, NULL, &si, &pi)) {
        fwprintf(stderr, L"mirage-browser: failed to start node.exe (%lu)\n", GetLastError());
        free(cmd);
        return 2;
    }
    WaitForSingleObject(pi.hProcess, INFINITE);
    DWORD code = 1;
    GetExitCodeProcess(pi.hProcess, &code);
    CloseHandle(pi.hProcess);
    CloseHandle(pi.hThread);
    free(cmd);
    return (int)code;
}

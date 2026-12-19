"""Verify the compiled FreeDrive Windows installer on an isolated private desktop."""
import argparse
import ctypes
from ctypes import wintypes as w
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time
import winreg

ROOT = Path(__file__).resolve().parents[1]
UNINSTALL_KEY = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\org.freedrive.desktop_is1"

# Standard Win32 STARTUPINFOW / PROCESS_INFORMATION structs for private desktop launch.
class StartupInfo(ctypes.Structure):
    _fields_ = [
        ("cb", w.DWORD), ("reserved", w.LPWSTR), ("desktop", w.LPWSTR), ("title", w.LPWSTR),
        ("x", w.DWORD), ("y", w.DWORD), ("x_size", w.DWORD), ("y_size", w.DWORD),
        ("x_chars", w.DWORD), ("y_chars", w.DWORD), ("fill", w.DWORD), ("flags", w.DWORD),
        ("show", w.WORD), ("cb_reserved2", w.WORD), ("lp_reserved2", ctypes.c_void_p),
        ("std_in", w.HANDLE), ("std_out", w.HANDLE), ("std_err", w.HANDLE),
    ]


class ProcessInfo(ctypes.Structure):
    _fields_ = [("process", w.HANDLE), ("thread", w.HANDLE), ("pid", w.DWORD), ("tid", w.DWORD)]


user = ctypes.WinDLL("user32", use_last_error=True)
kernel = ctypes.WinDLL("kernel32", use_last_error=True)
user.CreateDesktopW.argtypes = [w.LPCWSTR, w.LPCWSTR, ctypes.c_void_p, w.DWORD, w.DWORD, ctypes.c_void_p]
user.CreateDesktopW.restype = w.HANDLE
user.CloseDesktop.argtypes = [w.HANDLE]
kernel.CreateProcessW.argtypes = [
    w.LPCWSTR, w.LPWSTR, ctypes.c_void_p, ctypes.c_void_p, w.BOOL, w.DWORD,
    ctypes.c_void_p, w.LPCWSTR, ctypes.POINTER(StartupInfo), ctypes.POINTER(ProcessInfo),
]
kernel.WaitForSingleObject.argtypes = [w.HANDLE, w.DWORD]
kernel.GetExitCodeProcess.argtypes = [w.HANDLE, ctypes.POINTER(w.DWORD)]
kernel.CloseHandle.argtypes = [w.HANDLE]
kernel.GetUserDefaultUILanguage.restype = w.WORD
user.GetWindowThreadProcessId.argtypes = [w.HWND, ctypes.POINTER(w.DWORD)]
user.GetWindowTextW.argtypes = [w.HWND, w.LPWSTR, ctypes.c_int]
user.IsWindowVisible.argtypes = [w.HWND]
user.PostMessageW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM]
user.SendMessageTimeoutW.argtypes = [
    w.HWND, w.UINT, w.WPARAM, w.LPARAM, w.UINT, w.UINT, ctypes.POINTER(ctypes.c_size_t),
]
ENUM_CALLBACK = ctypes.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
user.EnumDesktopWindows.argtypes = [w.HANDLE, ENUM_CALLBACK, w.LPARAM]
user.EnumChildWindows.argtypes = [w.HWND, ENUM_CALLBACK, w.LPARAM]

EXPECTED_UI = {
    "english": ("Setup - FreeDrive", "Select Destination Location"),
    "chinesesimplified": ("安装 - FreeDrive", "选择目标位置"),
    "chinesetraditional": ("安裝程式", "選擇目的資料夾"),
}


def expected_system_language(ui_lcid: int) -> str:
    if ui_lcid == 0x0804:
        return "chinesesimplified"
    if ui_lcid == 0x0404:
        return "chinesetraditional"
    # Primary language ID 0x04 is Chinese; Singapore/others fall back to the first Chinese entry.
    if (ui_lcid & 0x03FF) == 0x0004:
        return "chinesesimplified"
    return "english"


def launch_on_desktop(desktop_name: str, args: list[str]) -> ProcessInfo:
    si = StartupInfo(cb=ctypes.sizeof(StartupInfo), desktop=desktop_name)
    pi = ProcessInfo()
    cmdline = ctypes.create_unicode_buffer(subprocess.list2cmdline(args))
    if not kernel.CreateProcessW(
        None, cmdline, None, None, False, 0x08000000, None, str(ROOT), ctypes.byref(si), ctypes.byref(pi)
    ):
        raise ctypes.WinError(ctypes.get_last_error())
    return pi


def wait_process(pi: ProcessInfo, timeout: float = 120.0) -> None:
    try:
        deadline = time.monotonic() + timeout
        while kernel.WaitForSingleObject(pi.process, 200) == 0x102:
            if time.monotonic() > deadline:
                raise TimeoutError(f"Process {pi.pid} timed out")
        code = w.DWORD()
        kernel.GetExitCodeProcess(pi.process, ctypes.byref(code))
        if code.value != 0:
            raise RuntimeError(f"Process {pi.pid} exited with code {code.value}")
    finally:
        kernel.CloseHandle(pi.thread)
        kernel.CloseHandle(pi.process)


def read_window_texts(desktop, title_substring: str) -> list[tuple[str, list[str]]]:
    found: list[tuple[str, list[str]]] = []

    @ENUM_CALLBACK
    def on_top(hwnd, _):
        if not user.IsWindowVisible(hwnd):
            return True
        buf = ctypes.create_unicode_buffer(512)
        user.GetWindowTextW(hwnd, buf, 512)
        if title_substring not in buf.value:
            return True
        children: list[str] = []

        @ENUM_CALLBACK
        def on_child(child_hwnd, __):
            cbuf = ctypes.create_unicode_buffer(1024)
            user.GetWindowTextW(child_hwnd, cbuf, 1024)
            if cbuf.value:
                children.append(cbuf.value)
            return True

        user.EnumChildWindows(hwnd, on_child, 0)
        found.append((buf.value, children))
        return True

    user.EnumDesktopWindows(desktop, on_top, 0)
    return found


def verify_languages(installer: Path, scratch: Path) -> None:
    ui_lcid = int(kernel.GetUserDefaultUILanguage())
    system_lang = expected_system_language(ui_lcid)
    for override in [None, "english", "chinesesimplified", "chinesetraditional"]:
        label = override or "system"
        selected = override or system_lang
        expected_title, expected_welcome = EXPECTED_UI[selected]
        desktop_name = f"FreeDrive-lang-{os.getpid()}-{label}"
        desktop = user.CreateDesktopW(desktop_name, None, None, 0, 0x10000000, None)
        if not desktop:
            raise ctypes.WinError(ctypes.get_last_error())
        log_path = scratch / f"lang-{label}.log"
        cmd = [str(installer), "/SP-", "/NORESTART", f"/LOG={log_path}"]
        if override:
            cmd.append(f"/LANG={override}")
        pi = None
        try:
            pi = launch_on_desktop(desktop_name, cmd)
            deadline = time.monotonic() + 30.0
            marker = f"FreeDrive installer language: {selected};"
            log_matched = False
            matched_window = None
            while time.monotonic() < deadline:
                if not log_matched and log_path.exists():
                    text = log_path.read_text(encoding="utf-8-sig", errors="replace")
                    if marker in text:
                        log_matched = True
                if log_matched:
                    windows = read_window_texts(desktop, "FreeDrive")
                    for title, children in windows:
                        if expected_title in title and any(expected_welcome in item for item in children):
                            matched_window = title
                            break
                    if matched_window:
                        break
                time.sleep(0.1)
            if not log_matched:
                raise AssertionError(f"{label}: log {log_path} missing expected marker {marker!r}")
            if not matched_window:
                windows = read_window_texts(desktop, "FreeDrive")
                raise AssertionError(
                    f"{label}: wizard text mismatch; expected title {expected_title!r} and {expected_welcome!r}, got {windows!r}"
                )
            print(f"PASS language[{label}]: ui=0x{ui_lcid:04x} resolved={selected} title={matched_window!r}")
        finally:
            if pi and pi.process:
                subprocess.run(["taskkill", "/PID", str(pi.pid), "/T", "/F"], capture_output=True, creationflags=0x08000000)
                kernel.CloseHandle(pi.thread)
                kernel.CloseHandle(pi.process)
            user.CloseDesktop(desktop)


def verify_install_lifecycle(installer: Path, scratch: Path) -> None:
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, UNINSTALL_KEY):
            print("SKIP lifecycle: existing FreeDrive installation detected in HKCU; preserving it")
            return
    except FileNotFoundError:
        pass

    target = scratch / "installed-app"
    profile = scratch / "profile"
    target.mkdir(parents=True, exist_ok=True)
    profile.mkdir(parents=True, exist_ok=True)
    (profile / "config.json").write_text('{"settings":{"closeToTray":false}}', encoding="utf-8")

    desktop_name = f"FreeDrive-lifecycle-{os.getpid()}"
    desktop = user.CreateDesktopW(desktop_name, None, None, 0, 0x10000000, None)
    if not desktop:
        raise ctypes.WinError(ctypes.get_last_error())
    try:
        install_log = scratch / "install.log"
        wait_process(
            launch_on_desktop(
                desktop_name,
                [
                    str(installer), "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART",
                    "/NOICONS", "/SP-", f"/DIR={target}", f"/LOG={install_log}",
                ],
            )
        )
        for rel in [
            "FreeDrive.exe",
            "components/rclone.exe",
            "components/openlist.exe",
            "licenses/FreeDrive-AGPL-3.0.txt",
            "licenses/Inno-Setup.txt",
            "manifest.json",
            "unins000.exe",
        ]:
            if not (target / rel).is_file():
                raise AssertionError(f"Installed directory missing {rel}")

        app = launch_on_desktop(desktop_name, [str(target / "FreeDrive.exe"), "--data-dir", str(profile)])
        try:
            found_hwnd = None
            deadline = time.monotonic() + 20.0

            @ENUM_CALLBACK
            def find_app(hwnd, _):
                nonlocal found_hwnd
                pid = w.DWORD()
                user.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
                if pid.value == app.pid and user.IsWindowVisible(hwnd):
                    buf = ctypes.create_unicode_buffer(256)
                    user.GetWindowTextW(hwnd, buf, 256)
                    if buf.value == "FreeDrive":
                        found_hwnd = hwnd
                        return False
                return True

            while found_hwnd is None and time.monotonic() < deadline:
                user.EnumDesktopWindows(desktop, find_app, 0)
                time.sleep(0.1)
            if found_hwnd is None:
                raise AssertionError("Installed FreeDrive.exe did not create a visible window")
            res = ctypes.c_size_t()
            if not user.SendMessageTimeoutW(found_hwnd, 0, 0, 0, 2, 1000, ctypes.byref(res)):
                raise AssertionError("Installed FreeDrive window did not respond")
            user.PostMessageW(found_hwnd, 0x0010, 0, 0)
            wait_process(app, 15.0)
            app = None
        finally:
            if app and app.process:
                subprocess.run(["taskkill", "/PID", str(app.pid), "/T", "/F"], capture_output=True, creationflags=0x08000000)
                kernel.CloseHandle(app.thread)
                kernel.CloseHandle(app.process)

        uninstall_log = scratch / "uninstall.log"
        wait_process(
            launch_on_desktop(
                desktop_name,
                [str(target / "unins000.exe"), "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", f"/LOG={uninstall_log}"],
            )
        )
        if (target / "FreeDrive.exe").exists():
            raise AssertionError("Uninstaller left FreeDrive.exe behind")
        try:
            with winreg.OpenKey(winreg.HKEY_CURRENT_USER, UNINSTALL_KEY):
                raise AssertionError("Uninstaller left HKCU uninstall registration behind")
        except FileNotFoundError:
            pass
        print("PASS lifecycle: installed, launched responsive FreeDrive, closed cleanly, and uninstalled")
    finally:
        user.CloseDesktop(desktop)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--installer", type=Path, help="Path to FreeDrive-<version>-Setup.exe")
    parser.add_argument("--full", action="store_true", help="Also run isolated silent install, launch and uninstall check")
    args = parser.parse_args()

    installer = args.installer
    if installer is None:
        build_info = ROOT / "output/release/build-info.json"
        info = json.loads(build_info.read_text(encoding="utf-8"))
        installer = ROOT / "output/release" / info["installer"]["file"]
    if not installer.is_file():
        raise SystemExit(f"Installer not found: {installer}")

    scratch = ROOT / "_temp" / f"installer-verify-{os.getpid()}"
    scratch.mkdir(parents=True, exist_ok=True)
    try:
        verify_languages(installer, scratch)
        if args.full:
            verify_install_lifecycle(installer, scratch)
    finally:
        shutil.rmtree(scratch, ignore_errors=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())

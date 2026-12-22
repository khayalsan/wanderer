#!/usr/bin/env python3
"""Test-compiled Browser viewport observer only, on a private synthetic Xvfb."""

import ast
import ctypes
import os
import re
import secrets
import socket
import struct
import subprocess as sp
import sys
import tempfile
import time
from pathlib import Path


def require(test, message):
    if not test:
        raise AssertionError(message)


class SourceWatch:
    """Watch synthetic candidates for IN_OPEN/ACCESS, not harmless metadata."""
    def __init__(self, directories):
        libc = ctypes.CDLL(None, use_errno=True)
        self.fd = libc.inotify_init1(os.O_CLOEXEC | os.O_NONBLOCK)
        if self.fd < 0:
            raise OSError(ctypes.get_errno(), "inotify_init1")
        try:
            for directory in directories:
                if libc.inotify_add_watch(self.fd, os.fsencode(directory), 0x21) < 0:
                    raise OSError(ctypes.get_errno(), "inotify_add_watch")
        except BaseException:
            os.close(self.fd)
            raise

    def checked_events(self):
        names = []
        while True:
            try:
                data = os.read(self.fd, 65536)
            except BlockingIOError:
                return names
            at = 0
            while at < len(data):
                _, mask, _, length = struct.unpack_from("iIII", data, at)
                require(mask & 0x4000 == 0, "inotify overflowed")
                name = data[at + 16:at + 16 + length].split(b"\0", 1)[0]
                if mask & 0x21 and name.endswith((b".png", b".jpg")):
                    names.append(name)
                at += 16 + length

    def close(self):
        os.close(self.fd)


VIEW = re.compile(
    r"^THUMBNAIL_VIEW pane=(\w+) tab=(\d+) mode=(\w+) frame=(\d+) cols=(\d+) "
    r"rendered=(\d+)\.\.(\d+) visible=(\d+)\.\.(\d+) rect=(\d+),(\d+),(\d+),(\d+) slots=(\[.*\])$"
)


class Driver:
    def __init__(self, xdotool, env, log):
        self.xdotool, self.env, self.log = xdotool, env, log
        until = time.monotonic() + 20
        while time.monotonic() < until:
            search = self.x("search", "--onlyvisible", "--name", "Wanderer Browser Fence Test", allow_failure=True)
            ids = search.stdout.strip().splitlines()
            if ids:
                self.window = ids[0]
                break
            time.sleep(0.15)
        else:
            raise AssertionError("native test Browser not viewable")
        self.x("windowfocus", "--sync", self.window)
        self.wait("BROWSER_PAINT pane=left", 0)
        self.wait("BROWSER_PAINT pane=right", 0)

    def x(self, *args, allow_failure=False):
        return sp.run([self.xdotool, *map(str, args)], env=self.env, timeout=6,
                      capture_output=True, text=True, check=not allow_failure)

    def mark(self):
        return self.log.stat().st_size

    def wait(self, pattern, start, timeout=5):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            with self.log.open("rb") as stream:
                stream.seek(start)
                for row in stream:
                    text = row.decode(errors="replace").rstrip()
                    if pattern in text:
                        return text
            time.sleep(0.05)
        raise AssertionError(f"missing {pattern} in {self.log.read_text().splitlines()[-20:]}")

    def key(self, *args):
        self.x("key", *args)

    def view(self, pane, mode, *, slots=None, changed_rect=None):
        for _ in range(16):
            offset = self.mark()
            self.key("F7")
            record = VIEW.match(self.wait("THUMBNAIL_VIEW", offset))
            if record and record[1] == pane and record[3] == mode:
                result = {
                    "tab": int(record[2]), "frame": int(record[4]), "cols": int(record[5]),
                    "rendered": (int(record[6]), int(record[7])),
                    "visible": (int(record[8]), int(record[9])),
                    "rect": tuple(map(int, record.groups()[9:13])),
                    "slots": ast.literal_eval(record[14]),
                }
                if ((slots is None or slots == result["slots"])
                        and (changed_rect is None or changed_rect != result["rect"])):
                    return result
            time.sleep(0.12)
        raise AssertionError(f"expected {pane}/{mode}/{slots}; {self.log.read_text().splitlines()[-25:]}")

    def remember(self, prove_current=False):
        for _ in range(8):
            offset = self.mark()
            self.key("F9")
            if not self.wait("THUMBNAIL_WITNESS", offset).endswith("captured"):
                time.sleep(0.12)
                continue
            if not prove_current:
                return
            offset = self.mark()
            self.key("F10")
            if self.wait("THUMBNAIL_REUSE", offset).endswith("current"):
                return
            time.sleep(0.12)
        raise AssertionError("could not capture a current painted result")

    def stale(self):
        offset = self.mark()
        self.key("F10")
        self.wait("THUMBNAIL_REUSE stale", offset)

    def wheel(self, surface, direction, n):
        x, y, width, height = surface["rect"]
        self.x("mousemove", "--window", self.window, x + width // 2, y + height // 2,
               "click", "--repeat", n, "--delay", 45, direction)
        time.sleep(0.25)

    def filter(self, text):
        self.key("ctrl+f")
        time.sleep(0.22)
        self.key("ctrl+a")
        if text:
            self.x("type", "--delay", 20, text)
        else:
            self.key("BackSpace")
        self.key("Return")
        time.sleep(0.35)


def expected(view, count, eligible):
    columns = view["cols"]
    rstart, rend = [v * columns for v in view["rendered"]]
    vstart, vend = [v * columns for v in view["visible"]]
    ordered = [*range(vstart, vend), *range(vend, rend), *range(rstart, vstart)]
    expected_slots = [slot for slot in ordered if slot < count and eligible(slot)][:48]
    require(view["slots"] == expected_slots, (view, expected_slots))


def native(driver):
    eligible = lambda n: n % 6 != 0
    left = driver.view("left", "List")
    require(left["rendered"][0] == 0 and left["cols"] == 1, left)
    expected(left, 85, eligible)
    driver.remember(prove_current=True)
    driver.key("F6")
    right = driver.view("right", "List")
    expected(right, 31, lambda _: True)
    driver.stale()
    driver.key("F6")
    returned = driver.view("left", "List", slots=left["slots"])
    require(returned["tab"] == left["tab"] and returned["frame"] > left["frame"], returned)
    driver.stale()

    # Real painted list no longer includes measurement probe row zero.
    driver.remember()
    driver.wheel(left, 5, 8)
    scrolled = driver.view("left", "List")
    require(scrolled["rendered"][0] > 0 and scrolled["visible"][0] > 0, scrolled)
    expected(scrolled, 85, eligible)
    driver.stale()

    # Wheel on the peer body does not nominate it or alter the active result.
    driver.wheel(right, 5, 5)
    active = driver.view("left", "List", slots=scrolled["slots"])
    require(active["rendered"] == scrolled["rendered"], active)
    driver.key("F6")
    peer_scroll = driver.view("right", "List")
    require(peer_scroll["rendered"][0] > 0, peer_scroll)
    expected(peer_scroll, 31, lambda _: True)
    driver.key("F6")
    driver.view("left", "List", slots=scrolled["slots"])

    driver.remember()
    driver.key("ctrl+2")
    grid = driver.view("left", "Grid")
    require(grid["cols"] >= 2, grid)
    expected(grid, 85, eligible)
    driver.stale()

    driver.remember()
    driver.x("windowsize", "--sync", driver.window, 1000, 640)
    resized = driver.view("left", "Grid", changed_rect=grid["rect"])
    expected(resized, 85, eligible)
    driver.stale()
    driver.x("windowsize", "--sync", driver.window, 1160, 720)
    expected(driver.view("left", "Grid", changed_rect=resized["rect"]), 85, eligible)
    driver.stale()

    driver.key("ctrl+1")
    driver.view("left", "List")
    driver.stale()

    driver.remember()
    driver.filter("Left020")
    filtered = driver.view("left", "List", slots=[0])
    expected(filtered, 1, lambda _: True)
    driver.stale()
    driver.filter("")
    require(len(driver.view("left", "List")["slots"]) > 1, "filter persisted")
    driver.stale()

    driver.remember()
    driver.filter("NothingCanMatchThisThumbnail")
    offset = driver.mark()
    driver.key("F7")
    require(driver.wait("THUMBNAIL_VIEW", offset) == "THUMBNAIL_VIEW unpainted",
            "empty viewport nominated slots")
    driver.stale()
    driver.filter("")
    driver.view("left", "List")

    driver.remember()
    driver.key("ctrl+t")
    new_tab = driver.view("left", "List", slots=[])
    require(new_tab["tab"] != left["tab"], new_tab)
    driver.stale()
    driver.key("ctrl+shift+Tab")
    require(driver.view("left", "List")["tab"] == left["tab"], "old tab not restored")
    driver.stale()


def main():
    require(len(sys.argv) == 5, "usage: verify_gpui_thumbnail_viewport_x11.py TEST_BINARY XVFB XAUTH XDOTOOL")
    test_bin, xvfb, xauth, xdo = sys.argv[1:]
    root = Path(tempfile.mkdtemp(prefix="wanderer-thumbnail-view-test-")).resolve()
    home = root / "home"
    left, right = home / "left", home / "right"
    for directory in [left, right, *(root / name for name in ("config", "cache", "data", "run"))]:
        directory.mkdir(parents=True, mode=0o700)
    for n in range(85):
        (left / f"Left{n:03}.{('png' if n % 6 else 'txt')}").write_bytes(b"Not decoded.\n")
    for n in range(31):
        (right / f"Peer{n:03}.jpg").write_bytes(b"Not decoded.\n")

    env = dict(os.environ, WANDERER_FENCE_FIXTURE=str(root), WANDERER_THUMBNAIL_PROBE="1",
               HOME=str(home), XDG_CONFIG_HOME=str(root / "config"), XDG_DATA_HOME=str(root / "data"),
               XDG_CACHE_HOME=str(root / "cache"), XDG_RUNTIME_DIR=str(root / "run"))
    env.pop("WAYLAND_DISPLAY", None)
    for _ in range(20):
        number = 1800 + secrets.randbelow(1600)
        with socket.socket() as port:
            try:
                port.bind(("127.0.0.1", 6000 + number))
                if not Path(f"/tmp/.X{number}-lock").exists():
                    break
            except OSError:
                pass
    else:
        raise AssertionError("no private Xvfb port")
    auth = root / "xauth"
    auth.touch(mode=0o600)
    env.update(DISPLAY=f"127.0.0.1:{number}", XAUTHORITY=str(auth))
    sp.run([xauth, "-f", str(auth), "add", env["DISPLAY"], ".", secrets.token_hex(16)],
           env=env, check=True, timeout=5)
    watch = SourceWatch([left, right])
    server = app = None
    log = root / "browser.log"
    try:
        with (root / "xvfb.log").open("w") as stream:
            server = sp.Popen([xvfb, f":{number}", "-noreset", "-nolisten", "local",
                               "-nolisten", "unix", "-listen", "tcp", "-auth", str(auth),
                               "-screen", "0", "1280x800x24"],
                              env=env, stdout=stream, stderr=sp.STDOUT)
        for _ in range(60):
            require(server.poll() is None, "private Xvfb exited")
            try:
                with socket.create_connection(("127.0.0.1", 6000 + number), timeout=0.1):
                    break
            except OSError:
                time.sleep(0.08)
        else:
            raise AssertionError("private Xvfb did not start")
        with log.open("w") as stream:
            app = sp.Popen([test_bin, "--ignored", "--exact", "browser_fence_test::actual_browser_x11_fence",
                            "--nocapture", "--test-threads=1"],
                           env=env, stdout=stream, stderr=sp.STDOUT)
        driver = Driver(xdo, env, log)
        native(driver)
        driver.key("F12")
        require(app.wait(timeout=8) == 0, f"native probe failed: {log}")
        require(watch.checked_events() == [], "Browser opened or read thumbnail candidates")
        # Prove the watcher with an open (no content read) after stopping Browser.
        with (left / "Left001.png").open("rb"):
            pass
        require(watch.checked_events() == [b"Left001.png"], "source watcher was not live")
        require(not (root / "config" / "wanderer-gpui").exists(), "fixture changed a profile")
        print(f"PASS Browser thumbnail nominations: painted slots only, List/Grid/filter/resize/scroll, peer and pane/tab ABA, no content opens ({root})")
    except BaseException:
        print(f"Thumbnail fixture evidence: {root}", file=sys.stderr)
        raise
    finally:
        watch.close()
        for process in (app, server):
            if process is not None and process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=3)
                except sp.TimeoutExpired:
                    process.kill()
                    process.wait(timeout=3)
        auth.unlink(missing_ok=True)


if __name__ == "__main__":
    main()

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
    def __init__(self, directories, *, lifecycle=False):
        # Only the stock refill proof needs close events as ordering barriers.
        self.mask = 0x31 if lifecycle else 0x21
        libc = ctypes.CDLL(None, use_errno=True)
        self.fd = libc.inotify_init1(os.O_CLOEXEC | os.O_NONBLOCK)
        if self.fd < 0:
            raise OSError(ctypes.get_errno(), "inotify_init1")
        try:
            for directory in directories:
                if libc.inotify_add_watch(self.fd, os.fsencode(directory), self.mask) < 0:
                    raise OSError(ctypes.get_errno(), "inotify_add_watch")
        except BaseException:
            os.close(self.fd)
            raise

    def checked_events(self, *, with_masks=False):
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
                if mask & (self.mask if with_masks else 0x21) and name.endswith((b".png", b".jpg")):
                    names.append((name, mask & self.mask) if with_masks else name)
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


def render_native(driver, watch):
    """Progress through actual Browser controls and read independent X pixels."""
    import io
    from PIL import Image, ImageChops

    def pixels():
        image = sp.run(["import", "-window", driver.window, "png:-"], env=driver.env,
                       check=True, timeout=8, capture_output=True)
        with Image.open(io.BytesIO(image.stdout)) as shot:
            return shot.convert("RGB")

    def empty_watch():
        require(watch.checked_events() == [], "non-admission caused a candidate open/read")

    def stage():
        offset = driver.mark()
        driver.key("F8")
        driver.wait("THUMBNAIL_DECODE staged", offset)
        events = watch.checked_events(with_masks=True)
        require(set(events) == {(b"Left001.jpg", 0x20), (b"Left001.jpg", 0x01)},
                ("only the nominated checked source should open and read", events))

    def key_record(key, record):
        offset = driver.mark()
        driver.key(key)
        return driver.wait(record, offset)

    def show():
        rendered = driver.mark()
        key_record("F11", "THUMBNAIL_EXPOSE approved")
        rect = driver.wait("THUMBNAIL_DRAW", rendered)
        return tuple(map(int, rect.split()[-1].split(",")))

    def rgb_proof(shot, rect):
        x, y, width, height = rect
        def at(offset):
            return shot.getpixel((x + width // 2, y + offset))
        red, blue = at(height // 4), at(3 * height // 4)
        return red[0] > 180 and red[2] < 50 and blue[2] > 180 and blue[0] < 50

    def absent(rect):
        key_record("F11", "THUMBNAIL_EXPOSE absent")
        require(not rgb_proof(pixels(), rect), "unsettled/stale pixels painted")
        empty_watch()

    left = driver.view("left", "List")
    key_record("F8", "THUMBNAIL_DECODE refused")  # List intentionally not wired
    driver.key("ctrl+2")
    grid = driver.view("left", "Grid")
    require(1 in grid["slots"], grid)
    empty_watch()  # grid construction and measurement are inert
    driver.wheel(grid, 5, 10)
    offscreen = driver.view("left", "Grid")
    require(1 not in offscreen["slots"], offscreen)
    key_record("F8", "THUMBNAIL_DECODE refused")
    empty_watch()
    driver.wheel(grid, 4, 25)
    driver.view("left", "Grid", slots=grid["slots"])

    # A real completed worker remains unpublished and is rejected after an
    # away/back ABA (same slot/order can return, never the old receipt).
    stage()
    driver.key("F6")
    driver.view("right", "List")
    key_record("F8", "THUMBNAIL_DECODE refused")  # inactive/peer never decoded
    empty_watch()
    driver.key("F6")
    driver.view("left", "Grid", slots=grid["slots"])
    key_record("F11", "THUMBNAIL_EXPOSE absent")
    empty_watch()

    before = pixels()
    stage()
    require(before.tobytes() == pixels().tobytes(), "worker published without the fixture release")
    rect = show()
    x, y, width, height = rect
    require((width, height) == (16, 32), ("orientation/contain", rect))
    after = pixels()
    require(rgb_proof(after, rect), ("oriented red/blue JPEG sample", rect))
    diff = ImageChops.difference(before, after).getbbox()
    require(diff and diff[0] >= x and diff[1] >= y
            and diff[2] <= x + width and diff[3] <= y + height, ("changed pixels outside tile", diff, rect))
    # Verify ordinary same-layout repaint did not decline the live image.
    driver.view("left", "Grid", slots=grid["slots"])
    require(rgb_proof(pixels(), rect), "live tile did not survive")
    empty_watch()

    driver.filter("NothingCanMatchThisThumbnail")
    absent(rect)
    driver.filter("")
    driver.view("left", "Grid")
    absent(rect)

    stage()
    rect = show()
    driver.x("windowsize", "--sync", driver.window, 1000, 640)
    driver.view("left", "Grid", changed_rect=grid["rect"])
    absent(rect)
    driver.x("windowsize", "--sync", driver.window, 1160, 720)
    driver.view("left", "Grid")
    absent(rect)

    stage()
    rect = show()
    driver.wheel(grid, 5, 10)
    driver.view("left", "Grid")
    absent(rect)
    driver.wheel(grid, 4, 25)
    driver.view("left", "Grid", slots=grid["slots"])
    absent(rect)

    stage()
    rect = show()
    driver.key("ctrl+t")
    driver.view("left", "List", slots=[])
    absent(rect)
    driver.key("ctrl+shift+Tab")
    require(driver.view("left", "Grid")["tab"] == left["tab"], "old tab not restored")
    absent(rect)

    stage()
    rect = show()
    driver.key("alt+Up")
    driver.view("left", "Grid", slots=[])
    absent(rect)
    driver.key("alt+Left")
    driver.view("left", "Grid", slots=grid["slots"])
    absent(rect)


def make_synthetic_photo(path):
    from PIL import Image
    from PIL.ImageDraw import Draw
    image = Image.new("RGB", (96, 48), (248, 16, 7))
    Draw(image).rectangle((48, 0, 95, 47), fill=(11, 19, 246))
    exif = image.getexif()
    exif[274] = 6  # clockwise: red left becomes top
    image.save(path, quality=100, subsampling=0, exif=exif)

def main():
    require(len(sys.argv) in (5, 6), "usage: verify_gpui_thumbnail_viewport_x11.py TEST_BINARY XVFB XAUTH XDOTOOL [--render]")
    test_bin, xvfb, xauth, xdo = sys.argv[1:5]
    render = sys.argv[5:] == ["--render"]
    require(len(sys.argv) == 5 or render, "unknown mode")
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
    env.pop("WANDERER_THUMBNAIL_RENDER", None)
    if render:
        (left / "Left001.png").unlink()
        make_synthetic_photo(left / "Left001.jpg")
        env["WANDERER_THUMBNAIL_RENDER"] = "1"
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
        if render:
            render_native(driver, watch)
        else:
            native(driver)
            driver.key("F8")  # With renderer off, this is the legacy status key.
        driver.key("F12")
        require(app.wait(timeout=8) == 0, f"native probe failed: {log}")
        if not render:
            require("THUMBNAIL_DECODE" not in log.read_text(), "renderer ran with fixture opt-in off")
        require(watch.checked_events() == [], "Browser opened or read thumbnail candidates")
        # Prove the watcher with an open (no content read) after stopping Browser.
        watched_name = "Left001.jpg" if render else "Left001.png"
        with (left / watched_name).open("rb"):
            pass
        require(watch.checked_events() == [watched_name.encode()], "source watcher was not live")
        require(not (root / "config" / "wanderer-gpui").exists(), "fixture changed a profile")
        if render:
            print(f"PASS Browser thumbnail synthetic render: checked one-file Grid job, oriented fitted X11 pixels, stale disposal and negative/positive inotify ({root})")
            return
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

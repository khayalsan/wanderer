#!/usr/bin/env python3
"""Private X11 driver for the ignored actual Browser Tags snapshot fixture."""

import ctypes
import io
import json
import os
from pathlib import Path
import re
import secrets
import socket
import struct
import subprocess as sp
import sys
import tempfile
import time

from PIL import Image


def ensure(ok, message):
    if not ok:
        raise AssertionError(message)


def wait(check, message, seconds=12):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        value = check()
        if value:
            return value
        time.sleep(0.13)
    raise AssertionError(message)


class Watch:
    """Observe content/data opens and access; not all metadata-only syscalls."""

    mask = 0x0001 | 0x0002 | 0x0008 | 0x0010 | 0x0020

    def __init__(self, directories):
        libc = ctypes.CDLL(None, use_errno=True)
        self.fd = libc.inotify_init1(os.O_CLOEXEC | os.O_NONBLOCK)
        if self.fd < 0:
            raise OSError(ctypes.get_errno(), "inotify_init1")
        self.names = {}
        try:
            for path in directories:
                wd = libc.inotify_add_watch(self.fd, os.fsencode(path), self.mask)
                if wd < 0:
                    raise OSError(ctypes.get_errno(), "inotify_add_watch")
                self.names[wd] = path.name
        except BaseException:
            self.close()
            raise

    def events(self):
        result = []
        while True:
            try:
                batch = os.read(self.fd, 32768)
            except BlockingIOError:
                return result
            offset = 0
            while offset < len(batch):
                wd, mask, _, width = struct.unpack_from("iIII", batch, offset)
                ensure(mask & 0x4000 == 0, "inotify overflowed")
                end = offset + 16 + width
                name = batch[offset + 16:end].split(b"\0", 1)[0].decode("ascii")
                if mask & self.mask:
                    result.append((self.names[wd], name, mask & self.mask))
                offset = end

    def close(self):
        os.close(self.fd)


class Browser:
    title = "Wanderer Tags Snapshot Fixture"
    center = (200, 140, 545, 660)
    peer = (575, 142, 900, 650)
    details = (920, 125, 1135, 620)

    def __init__(self, xdotool, env, log):
        self.xdotool, self.env, self.log = xdotool, env, log
        self.window = wait(
            lambda: self.x("search", "--onlyvisible", "--name", self.title, check=False)
            .stdout.strip().splitlines(),
            "private Tags Browser window absent",
        )[0]
        self.x("windowfocus", "--sync", self.window)

    def x(self, *args, check=True):
        return sp.run([self.xdotool, *map(str, args)], env=self.env, check=check,
                      timeout=8, capture_output=True, text=True)

    def key(self, key):
        self.x("key", key)

    def line(self, marker, offset):
        def read():
            with self.log.open("rb") as stream:
                stream.seek(offset)
                return next((line for line in stream.read().decode().splitlines() if marker in line), None)
        return wait(read, f"no {marker!r} in fixture trace")

    def checkpoint(self, key, marker):
        offset = self.log.stat().st_size
        self.key(key)
        return self.line(marker, offset)

    def shot(self):
        shot = sp.run(["import", "-window", self.window, "png:-"], env=self.env, check=True,
                      timeout=12, capture_output=True).stdout
        with Image.open(io.BytesIO(shot)) as image:
            out = image.convert("RGB")
            ensure(out.size == (1140, 735), ("unexpected fixture frame", out.size))
            return out

    def words(self, region):
        x0, y0, x1, y1 = region
        data = io.BytesIO()
        self.shot().crop(region).resize(((x1-x0)*2, (y1-y0)*2)).save(data, format="PNG")
        result = sp.run(["tesseract", "stdin", "stdout", "--psm", "11", "tsv"], env=self.env,
                        input=data.getvalue(), capture_output=True, check=True, timeout=10)
        return [row for line in result.stdout.decode().splitlines()[1:]
                if len((row := line.split("\t", 11))) == 12 and row[0] == "5" and row[11]]

    def find(self, label, region):
        wanted = label.casefold().split()
        words = self.words(region)
        for start in range(len(words) - len(wanted) + 1):
            group = words[start:start+len(wanted)]
            found = [re.sub(r"[^a-z0-9]", "", cell[11].casefold()) for cell in group]
            if wanted == found:
                x, y = int(group[0][6]), int(group[0][7])
                return region[0] + x//2 + 9, region[1] + y//2 + int(group[0][9])//4
        return None

    def has(self, label, region):
        return wait(lambda: self.find(label, region), f"no painted {label!r} in region {region}")

    def click(self, label, region, times=1, button=1):
        x, y = self.has(label, region)
        self.x("mousemove", "--window", self.window, x, y, "click", "--repeat", times, "--delay", "95", button)

    def model(self, pane="left", unchanged=True, shown=False):
        verdict = (f"TAGS_MODEL active={pane} unchanged={str(unchanged).lower()} "
                   f"shown={str(shown).lower()}")
        return self.checkpoint("F7", verdict)


def make_fixture(root):
    relatives = (
        "home", "home/left", "home/right", "targets", "targets/CollectionA",
        "targets/CollectionB", "targets/CollectionB/SavedFolder", "transfers", "spare",
        "config", "data", "cache", "run", "config-empty", "data-empty",
    )
    for relative in relatives:
        (root / relative).mkdir(mode=0o700)
    (root / "home/left/OrdinaryLeft.txt").write_bytes(b"synthetic ordinary witness\n")
    (root / "home/right/OrdinaryPeer.txt").write_bytes(b"synthetic peer witness\n")
    image = root / "targets/CollectionA/NotOpened.png"
    image.write_bytes(b"not opened or decoded by the Browser\n")
    folder = root / "targets/CollectionB/SavedFolder"
    (folder / "NotListed.jpg").write_bytes(b"read-only sentinel\n")
    (root / "targets/CollectionB/Linked.png").symlink_to(image)

    def tagged(number, name, path, folder=False):
        return {
            "id": f"{number:032x}", "name": name, "tagIds": [f"{1:032x}"],
            "identity": {
                "path": str(path), "filesystemId": "a0000000000000000000000000000001",
                "objectId": "0000ef53:00000001:01", "birth": "1", "isDirectory": folder,
            },
        }

    snapshot = json.dumps({
        "format": "wanderer-tags-transfer", "version": 1, "source": "1.5.0", "platform": "linux",
        "catalog": {"version": 1, "tags": [{"id": f"{1:032x}", "name": "Slate Collection"}],
                    "assignments": [
                        tagged(2, "Amber record", image), tagged(3, "Birch record", folder, True),
                        tagged(4, "Cedar record", root / "targets/CollectionB/Linked.png"),
                        tagged(5, "Dune record", root / "targets/CollectionA/Missing.jpg"),
                    ]},
    }).encode()
    source = root / "transfers/Tags.json"
    source.write_bytes(snapshot)
    source.chmod(0o600)
    return source, snapshot, image


def exercise(browser, source, snapshot):
    # Set up genuine ordinary active-tab ABA and record the original states
    # only once both panes and the two left tabs have actually settled.
    browser.has("ordinarylefttxt", browser.center)
    browser.has("ordinarypeertxt", browser.peer)
    browser.key("ctrl+t")
    browser.has("left", browser.center)
    browser.key("ctrl+shift+Tab")
    browser.click("ordinarylefttxt", browser.center)
    browser.model()
    peer_pixels = browser.shot().crop(browser.peer).tobytes()

    browser.checkpoint("F8", "TAGS_REVIEW staged")
    browser.checkpoint("F11", "TAGS_RELEASE shown")
    browser.has("slate collection", browser.center)
    browser.has("choose a saved reference", browser.details)
    browser.model(shown=True)
    ensure(browser.shot().crop(browser.peer).tobytes() == peer_pixels, "peer changed when opening Tags")

    browser.click("amber record", browser.center)
    browser.has("amber record", browser.details)
    browser.has("recorded file", browser.details)
    browser.has("not verified", browser.details)
    browser.click("birch record", browser.center)
    browser.has("birch record", browser.details)
    browser.has("recorded folder", browser.details)
    browser.key("Return")
    browser.key("space")
    browser.click("amber record", browser.center, times=2)
    browser.has("amber record", browser.details)
    browser.click("amber record", browser.center, button=3)
    browser.has("not verified", browser.details)
    captured = " ".join(row[11].casefold() for row in browser.words(browser.details))
    ensure(not re.search(r"show in folder|notopened|collectiona|open with|preview", captured),
           ("unexpected target action/path in Details", captured))
    browser.model(shown=True)
    ensure(browser.shot().crop(browser.peer).tobytes() == peer_pixels, "peer changed after tag selection")

    browser.checkpoint("Escape", "TAGS_HIDE")
    browser.has("ordinarylefttxt", browser.details)
    browser.model()

    # Retain a real prepared transfer only in the fixture; user input moves the
    # ordinary Browser away and back before release. Neither roundtrip can
    # reauthorize that reviewed result.
    browser.checkpoint("F8", "TAGS_REVIEW staged")
    browser.key("F6")
    browser.model("right")
    browser.key("F6")
    browser.model()
    browser.checkpoint("F11", "TAGS_RELEASE stale owner")

    browser.checkpoint("F8", "TAGS_REVIEW staged")
    browser.key("ctrl+Tab")
    browser.has("left", browser.center)
    browser.key("ctrl+shift+Tab")
    browser.has("ordinarylefttxt", browser.details)
    browser.model()
    browser.checkpoint("F11", "TAGS_RELEASE stale owner")

    browser.checkpoint("F8", "TAGS_REVIEW staged")
    # Escape above closes the installed Tags surface. While a transfer is
    # only staged, ordinary Browser keys remain available for pane/tab ABA.
    # Use real window focus loss to cancel that uninstalled request.
    offset = browser.log.stat().st_size
    witness = sp.Popen(["xmessage", "-geometry", "100x55+0+0", "Tags focus witness"],
                       env=browser.env, stdout=sp.DEVNULL, stderr=sp.DEVNULL)
    try:
        other = wait(lambda: browser.x("search", "--onlyvisible", "--class", "[Xx]message", check=False)
                     .stdout.strip().splitlines(), "private focus witness not viewable")[0]
        browser.x("windowfocus", "--sync", other)
        browser.line("TAGS_HIDE", offset)
        browser.x("windowfocus", "--sync", browser.window)
    finally:
        witness.terminate()
        witness.wait(timeout=6)
    browser.checkpoint("F11", "TAGS_RELEASE absent")

    # Deliberate runner write, not Browser I/O: replacement prepared outside
    # the watched transfer directory, on the same private mount.
    browser.checkpoint("F8", "TAGS_REVIEW staged")
    before = source.stat()
    replacement = source.parent.parent / "spare/replacement.json"
    replacement.write_bytes(snapshot)
    replacement.chmod(0o600)
    os.utime(replacement, ns=(before.st_atime_ns, before.st_mtime_ns))
    os.replace(replacement, source)
    after = source.stat()
    ensure(after.st_ino != before.st_ino and after.st_mtime_ns == before.st_mtime_ns,
           "source replacement was not a same-byte/time different object")
    browser.checkpoint("F11", "TAGS_RELEASE changed source")
    browser.model()

    # A fresh explicit review, not stale replay, can load the new attachment.
    browser.checkpoint("F8", "TAGS_REVIEW staged")
    browser.checkpoint("F11", "TAGS_RELEASE shown")
    browser.has("slate collection", browser.center)
    browser.checkpoint("Escape", "TAGS_HIDE")
    browser.model()


def main():
    ensure(len(sys.argv) == 5, "usage: verify_gpui_tags_snapshot_x11.py TEST_BINARY XVFB XAUTH XDOTOOL")
    binary, xvfb, xauth, xdotool = sys.argv[1:]
    root = Path(tempfile.mkdtemp(prefix="wanderer-tags-browser.")).resolve()
    ensure(str(root).startswith("/workspace/scratch/"), "set TMPDIR to an isolated workspace directory")
    source, snapshot, target = make_fixture(root)
    for _ in range(24):
        display = 1800 + secrets.randbelow(1500)
        with socket.socket() as port:
            try:
                port.bind(("127.0.0.1", 6000 + display))
                if not Path(f"/tmp/.X{display}-lock").exists():
                    break
            except OSError:
                pass
    else:
        raise AssertionError("private Xvfb display unavailable")
    auth = root / "auth"
    auth.touch(mode=0o600)
    env = dict(os.environ, DISPLAY=f"127.0.0.1:{display}", XAUTHORITY=str(auth),
               WANDERER_BROWSER_TAGS_FIXTURE=str(root), HOME=str(root / "home"),
               XDG_CONFIG_HOME=str(root / "config"), XDG_DATA_HOME=str(root / "data"),
               XDG_CACHE_HOME=str(root / "cache"), XDG_RUNTIME_DIR=str(root / "run"),
               XDG_CONFIG_DIRS=str(root / "config-empty"), XDG_DATA_DIRS=str(root / "data-empty"))
    env.pop("WAYLAND_DISPLAY", None)
    sp.run([xauth, "-f", str(auth), "add", env["DISPLAY"], ".", secrets.token_hex(16)],
           env=env, capture_output=True, timeout=5, check=True)
    watcher = Watch([root / "transfers", root / "targets", target.parent,
                     root / "targets/CollectionB", root / "targets/CollectionB/SavedFolder"])
    xv = app = browser = None
    try:
        with (root / "xvfb.log").open("w") as log:
            xv = sp.Popen([xvfb, f":{display}", "-noreset", "-nolisten", "local", "-nolisten", "unix",
                           "-listen", "tcp", "-auth", str(auth), "-screen", "0", "1280x850x24"],
                          env=env, stdout=log, stderr=sp.STDOUT)

        def listen():
            ensure(xv.poll() is None, "our private Xvfb exited")
            try:
                with socket.create_connection(("127.0.0.1", 6000+display), timeout=0.25):
                    return True
            except OSError:
                return False

        wait(listen, "our private Xvfb did not listen")
        with (root / "browser.log").open("w") as log:
            app = sp.Popen([binary, "--ignored", "--exact",
                            "browser_tags_test::actual_browser_checked_tags_snapshot_x11",
                            "--nocapture", "--test-threads=1"],
                           env=env, stdout=log, stderr=sp.STDOUT)
        browser = Browser(xdotool, env, root / "browser.log")
        exercise(browser, source, snapshot)
        browser.key("F12")
        ensure(app.wait(timeout=8) == 0, "ignored actual Browser proof failed")

        trace = watcher.events()
        # The checked reader holds its nominated source parent. Opening and
        # closing that known source directory is expected; enumerating it,
        # accessing other source files, or touching any target is not.
        ensure(all(directory == "transfers"
                   and (name == "Tags.json" or (name == "" and mask in (0x20, 0x10)))
                   for directory, name, mask in trace),
               ("unexpected target/source data or directory activity", trace))
        flags = [mask for _, name, mask in trace if name == "Tags.json"]
        ensure(0x20 in flags and 0x01 in flags and 0x10 in flags and not any(mask & 0x0a for mask in flags),
               ("only checked source should be opened, read and closed", flags))
        # Independent positive controls, after and separate from app I/O.
        target.read_bytes()
        with os.scandir(target.parent) as listing:
            ensure(next(listing).name == target.name, "wrong target directory fixture")
        seen = watcher.events()
        ensure(any(name == "NotOpened.png" and mask & 0x01 for _, name, mask in seen)
               and any(directory == "CollectionA" and not name and mask & 0x01
                       for directory, name, mask in seen),
               "target file or directory data-watch positive control failed")
        ensure(not (root / "config/wanderer-gpui").exists(), "fixture wrote a GPUI profile")
        print(f"PASS actual X11 Browser inert Tags/Details, source and pane/tab ABA, JSON-only data access ({root})")
    except BaseException:
        print(f"Fixture evidence: {root}", file=sys.stderr)
        if browser is not None and app is not None and app.poll() is None:
            try:
                browser.shot().save(root / "failure.png")
            except Exception:
                pass
        raise
    finally:
        watcher.close()
        for process in (app, xv):
            if process is not None and process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=4)
                except sp.TimeoutExpired:
                    process.kill()
                    process.wait(timeout=4)
        auth.unlink(missing_ok=True)


if __name__ == "__main__":
    main()

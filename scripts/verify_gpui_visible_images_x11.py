#!/usr/bin/env python3
"""Drive the ordinary, opt-in Grid action in a synthetic private X11 window."""
from collections import defaultdict
import io
import os
from pathlib import Path
import re
import secrets
import socket
import subprocess as sp
import sys
import tempfile
import time

from PIL import Image
from PIL.ImageDraw import Draw
from verify_gpui_thumbnail_viewport_x11 import SourceWatch, require


def wait(check, message):
    for _ in range(36):
        outcome = check()
        if outcome:
            return outcome
        time.sleep(0.16)
    raise AssertionError(message)


def photo(path, top, bottom):
    image = Image.new("RGB", (96, 48), top)
    Draw(image).rectangle((48, 0, 95, 47), fill=bottom)
    exif = image.getexif()
    exif[274] = 6
    image.save(path, quality=100, subsampling=0, exif=exif)


class Browser:
    def __init__(self, xdo, env):
        self.xdo, self.env = xdo, env
        self.window = wait(lambda: self.x("search", "--onlyvisible", "--name", "Wanderer", allow_failure=True).stdout.strip().splitlines(), "normal Browser window absent")[0]
        self.x("windowfocus", "--sync", self.window)

    def x(self, *command, allow_failure=False):
        return sp.run([self.xdo, *map(str, command)], env=self.env, check=not allow_failure,
                      capture_output=True, text=True, timeout=6)

    def key(self, *keys):
        self.x("key", *keys)

    def shot(self):
        data = sp.run(["import", "-window", self.window, "png:-"], env=self.env,
                      check=True, timeout=8, capture_output=True).stdout
        with Image.open(io.BytesIO(data)) as image:
            return image.convert("RGB")

    def recognized(self, label, region):
        shot = self.shot()
        xoffset, yoffset, right, bottom = region(shot.width, shot.height)
        area = shot.crop((xoffset, yoffset, right, bottom)).resize(((right - xoffset) * 2, (bottom - yoffset) * 2))
        data = io.BytesIO()
        area.save(data, format="PNG")
        out = sp.run(["tesseract", "stdin", "stdout", "--psm", "11", "tsv"], input=data.getvalue(),
                     check=True, capture_output=True, timeout=8).stdout.decode()
        rows = []
        for record in out.splitlines()[1:]:
            item = record.split("\t", 11)
            if len(item) == 12 and item[0] == "5" and item[11].strip():
                rows.append(item)
        words = label.lower().split()
        for i in range(len(rows) - len(words) + 1):
            group = rows[i:i + len(words)]
            if [item[11].lower() for item in group] == words:
                x0 = int(group[0][6])
                x1 = int(group[-1][6]) + int(group[-1][8])
                y = int(group[0][7]) + int(group[0][9]) // 2
                return (xoffset + (x0 + x1) // 4, yoffset + y // 2)

    def footer_label(self, label):
        return self.recognized(label, lambda w, h: (0, max(0, h - 85), w, h))

    def pane_footer(self, label, pane):
        point = self.footer_label(label)
        if point and (point[0] < self.shot().width // 2) == (pane == "left"):
            return point

    def click_preview(self, show=True, pane=None):
        label = "Preview visible images" if show else "Hide image previews"
        x, y = wait(lambda: self.pane_footer(label, pane) if pane else self.footer_label(label),
                    f"normal {label} control absent in {pane or 'single'} pane")
        self.x("mousemove", "--window", self.window, x, y, "click", 1)

    def scroll(self, direction, times):
        shot = self.shot()
        self.x("mousemove", "--window", self.window, shot.width // 2 - 45, shot.height // 2,
               "click", "--repeat", times, "--delay", 45, direction)
        time.sleep(0.24)


def pixels_for(shot, hue):
    coords = []
    for y in range(120, shot.height - 50):
        for x in range(120, shot.width - 120):
            r, g, b = shot.getpixel((x, y))
            if hue == "red" and r >= 212 and g <= 30 and b <= 30:
                coords.append((x, y))
            if hue == "blue" and r <= 30 and g <= 35 and b >= 211:
                coords.append((x, y))
            if hue == "magenta" and r >= 217 and g <= 28 and b >= 217:
                coords.append((x, y))
    return coords


def drained_cycles(watch, expected):
    """Observe open -> one or more access events -> close, once per source.

    Close events distinguish separated openings. Linux may combine consecutive
    identical access notifications, so this does not count read syscalls.
    """
    sequences = defaultdict(list)

    def collect():
        for leaf, mask in watch.checked_events(with_masks=True):
            require(leaf in expected, ("out-of-batch access", leaf, mask))
            sequences[leaf].append(mask)
        return {leaf for leaf, values in sequences.items() if 0x10 in values} == expected

    wait(collect, f"did not drain the settled source set: {expected}")
    time.sleep(0.20)
    collect()
    for leaf in expected:
        values = sequences[leaf]
        require(len(values) >= 3 and values[0] == 0x20 and values[-1] == 0x10
                and all(event == 0x01 for event in values[1:-1]),
                ("expected one observed open/access/close cycle", leaf, values))
    return sequences


def run_main(browser, watch, right):
    active = "Hide image previews"
    idle = "Preview visible images"
    browser.key("ctrl+2")
    wait(lambda: browser.footer_label(idle), "Grid action absent")
    require(watch.checked_events() == [], "normal default/measurement opened file data")
    require(not pixels_for(browser.shot(), "red"), "normal default rendered thumbnail")

    baseline = browser.shot()
    ink = io.BytesIO()
    baseline.resize((baseline.width * 2, baseline.height * 2)).save(ink, format="PNG")
    visible_names = sp.run(["tesseract", "stdin", "stdout", "--psm", "11"], input=ink.getvalue(),
                           check=True, timeout=8, capture_output=True).stdout.decode()
    require(re.search(r"left[o0][o0]8", re.sub(r"\s+", "", visible_names), re.IGNORECASE),
            "ninth candidate not visible, so this would not prove the attempt cap")
    browser.click_preview()
    expected = {f"Left{n:03}.jpg".encode() for n in range(8)}
    drained_cycles(watch, expected)
    shot = wait(lambda: (image if pixels_for((image := browser.shot()), "magenta") else None),
                "eighth image did not render after earlier success and failure")
    wait(lambda: browser.footer_label(active), "active one-shot indicator absent")
    red = pixels_for(shot, "red")
    blue = pixels_for(shot, "blue")
    require(red and blue and max(y for _, y in red) < min(y for _, y in blue),
            "independent normal-window EXIF color/orientation proof failed")
    # The malformed second tile was opened/closed (above), but must keep its
    # original icon. At default zoom it is immediately one 112 px tile right
    # of the independently located first image.
    failed_x = (min(x for x, _ in red) + max(x for x, _ in red)) // 2 + 112
    y0, y1 = min(y for _, y in red), max(y for _, y in blue)
    failed_well = (failed_x - 17, y0 - 3, failed_x + 17, y1 + 4)
    require(shot.crop(failed_well).tobytes() == baseline.crop(failed_well).tobytes(),
            "failed image changed the ordinary glyph pixels")
    # Force ordinary new hover paints over the same view without scrolling.
    for offset in (-18, 14, 50):
        browser.x("mousemove", "--window", browser.window, failed_x + offset, y0 + 12)
        time.sleep(0.09)
        browser.shot()
    require(watch.checked_events(with_masks=True) == [], "benign repaints reopened settled sources")

    browser.click_preview(False)
    wait(lambda: browser.footer_label(idle), "Hide action did not reset")
    require(not pixels_for(browser.shot(), "red"), "Hide retained a stale frame")
    require(watch.checked_events() == [], "Hide opened candidate data")

    # A 69 px wheel step clips the first 97 px virtual line. Its wells
    # might still paint, but the entire first tile is not visible.
    browser.scroll(5, 1)
    browser.click_preview()
    time.sleep(0.38)
    partial_touches = set(watch.checked_events())
    require(not partial_touches.intersection({b"Left000.jpg", b"Left001.jpg", b"Left002.jpg"}),
            ("partially visible first virtual line opened a file", partial_touches))
    require(not pixels_for(browser.shot(), "red"), "partially visible stale tile painted")
    browser.scroll(4, 1)
    wait(lambda: browser.footer_label(idle), "partial-to-full scroll did not reset")
    require(watch.checked_events() == [], "return to a full tile implicitly read data")

    browser.scroll(5, 8)
    require(watch.checked_events() == [], "offscreen scrolling read data while off")
    browser.click_preview()
    wait(lambda: browser.footer_label(active), "scrolled Grid action did not arm")
    kinds = set(wait(watch.checked_events, "scrolled request did not access visible source"))
    require(kinds and kinds <= {b"Left040.jpg", b"Left045.jpg", b"Left050.jpg"},
            ("measurement-only/overscan source was read", kinds))
    time.sleep(0.22)
    require(not pixels_for(browser.shot(), "red"), "wrong old leading tile painted")
    kinds |= set(watch.checked_events())
    require(0 < len(kinds) <= 8 and kinds <= {b"Left040.jpg", b"Left045.jpg", b"Left050.jpg"},
            ("late unexpected candidate count or source", kinds))
    browser.scroll(4, 20)
    wait(lambda: browser.footer_label(idle), "wheel failed to reset batch")
    require(watch.checked_events() == [], "returning viewport resumed old request")

    browser.click_preview()
    wait(lambda: pixels_for(browser.shot(), "red"), "restored start did not repaint on explicit opt-in")
    watch.checked_events()
    browser.key("ctrl+f")
    browser.x("type", "NoImageWillMatch")
    time.sleep(0.24)
    browser.key("Return")
    wait(lambda: not pixels_for(browser.shot(), "red"), "filtered view retained prior image")
    require(watch.checked_events() == [], "filter triggered images read")
    browser.key("ctrl+f")
    browser.key("ctrl+a")
    browser.key("BackSpace")
    browser.key("Return")
    wait(lambda: browser.footer_label(idle), "return from filter did not reset")
    require(not pixels_for(browser.shot(), "red") and watch.checked_events() == [],
            "filter away/back replayed old request")

    browser.click_preview()
    wait(lambda: pixels_for(browser.shot(), "red"), "before resize no image")
    watch.checked_events()
    browser.x("windowsize", "--sync", browser.window, 1010, 690)
    wait(lambda: browser.footer_label(idle), "resizing did not reset")
    require(not pixels_for(browser.shot(), "red") and watch.checked_events() == [],
            "resize retained prior output or started another request")

    # Opening an ordinary Terminal changes pane geometry without a window
    # resize. The footer moves; neither open nor close can resume the batch.
    before_terminal = wait(lambda: browser.footer_label(idle), "old footer missing")
    browser.click_preview()
    drained_cycles(watch, expected)
    wait(lambda: pixels_for(browser.shot(), "red"), "before Terminal no image")
    browser.key("ctrl+grave")
    upper_footer = wait(lambda: browser.recognized(idle, lambda w,h: (0,h//2,w,h-85)),
                        "Terminal did not move the live file pane footer")
    require(upper_footer[1] < before_terminal[1] - 80, ("wrong Terminal geometry", upper_footer, before_terminal))
    require(not pixels_for(browser.shot(), "red") and watch.checked_events() == [],
            "Terminal geometry retained old pictures or started a refill")
    # Button, not Control+grave (the shortcut focuses an existing terminal).
    browser.x("mousemove", "--window", browser.window, 960, 21, "click", 1)
    wait(lambda: browser.footer_label(idle), "closing Terminal did not restore original footer")
    require(not pixels_for(browser.shot(), "red") and watch.checked_events() == [],
            "same-geometry Terminal roundtrip restarted images")

    browser.key("ctrl+shift+F6")
    time.sleep(0.32)
    browser.key("F6")
    browser.key("ctrl+l")
    browser.key("ctrl+a")
    browser.x("type", str(right))
    browser.key("Return")
    def peer_list_painted():
        shot = browser.shot()
        require(shot.size == (1010, 690), "unexpected pane-control layout dimensions")
        ink = io.BytesIO()
        shot.crop((499, 246, 765, 430)).resize((532, 368)).save(ink, format="PNG")
        transcript = sp.run(["tesseract", "stdin", "stdout", "--psm", "11"],
                            input=ink.getvalue(), check=True, timeout=8,
                            capture_output=True).stdout.decode()
        return re.search(r"peer[o0][o0]1", re.sub(r"\s+", "", transcript), re.IGNORECASE)
    # The visible row proves the asynchronous path operation completed. A
    # fixed sleep can send a shortcut to the still-open path editor instead.
    wait(peer_list_painted, "peer listing did not settle in the right pane")
    browser.x("mousemove", "--window", browser.window, 742, 624, "click", 1)
    browser.key("ctrl+2")
    wait(lambda: browser.pane_footer(idle, "right"), "right Grid had no one-shot action")
    require(watch.checked_events() == [], "peer opened content without opt-in")
    browser.x("mousemove", "--window", browser.window, 457, 624, "click", 1)
    wait(lambda: browser.pane_footer(idle, "left"), "return to left Grid failed")
    browser.click_preview(pane="left")
    visible = wait(lambda: pixels_for(browser.shot(), "red"), "split left image not painted")
    width = browser.shot().width
    require(max(x for x, _ in visible) < width // 2, "left opt-in painted the peer")
    time.sleep(0.2)
    touched = set(watch.checked_events())
    require(b"Left000.jpg" in touched and touched <= {f"Left{n:03}.jpg".encode() for n in range(8)},
            ("split opt-in opened peer or non-nominated data", touched))
    browser.key("F6")
    wait(lambda: browser.pane_footer(idle, "right"), "pane switch did not reset the opt-in")
    require(not pixels_for(browser.shot(), "red") and watch.checked_events() == [],
            "pane switch retained or started data work")
    browser.click_preview(pane="right")
    visible = wait(lambda: pixels_for(browser.shot(), "red"), "explicit peer opt-in did not load")
    require(min(x for x, _ in visible) >= width // 2, "right opt-in painted the left pane")
    drained_cycles(watch, {b"Peer001.jpg"})
    browser.key("F6")
    wait(lambda: browser.pane_footer(idle, "left"), "right away/back did not reset")
    require(not pixels_for(browser.shot(), "red") and watch.checked_events() == [],
            "right away/back reactivated images")
    browser.click_preview()
    wait(lambda: pixels_for(browser.shot(), "red"), "without this opt-in tab test is vacuous")
    watch.checked_events()
    browser.key("ctrl+t")
    wait(lambda: not pixels_for(browser.shot(), "red"), "new tab retained stale frame")
    browser.key("ctrl+shift+Tab")
    wait(lambda: browser.footer_label(idle), "return to original tab failed to reset")
    require(not pixels_for(browser.shot(), "red") and watch.checked_events() == [],
            "tab roundtrip reopened old output")

    browser.click_preview()
    wait(lambda: pixels_for(browser.shot(), "red"), "without this opt-in navigation test is vacuous")
    watch.checked_events()
    browser.key("alt+Up")
    wait(lambda: not pixels_for(browser.shot(), "red"), "navigated folder retained prior image")
    browser.key("alt+Left")
    wait(lambda: browser.footer_label(idle), "folder roundtrip did not settle")
    require(not pixels_for(browser.shot(), "red") and watch.checked_events() == [],
            "folder roundtrip restarted work")

    browser.click_preview()
    wait(lambda: pixels_for(browser.shot(), "red"), "without this opt-in focus test is vacuous")
    watch.checked_events()
    foreign = sp.Popen(["xmessage", "-name", "ThumbnailFocusWitness", "-geometry", "100x55+0+0",
                        "Focus witness"], env=browser.env, stdout=sp.DEVNULL, stderr=sp.DEVNULL)
    try:
        witness = wait(lambda: browser.x("search", "--onlyvisible", "--class", "[Xx]message", allow_failure=True)
                       .stdout.strip().splitlines(), "private focus witness not viewable")[0]
        browser.x("windowfocus", "--sync", witness)
        time.sleep(0.3)
        browser.x("windowfocus", "--sync", browser.window)
        wait(lambda: browser.footer_label(idle), "X11 focus roundtrip did not reset")
        require(not pixels_for(browser.shot(), "red") and watch.checked_events() == [],
                "focus roundtrip retained pixels or started a read")
    finally:
        foreign.terminate()
        foreign.wait(timeout=6)


def main(cases=run_main, surface="Grid"):
    require(len(sys.argv) == 5, "usage: verify_gpui_visible_images_x11.py BINARY XVFB XAUTH XDOTOOL")
    binary, xvfb, xauth, xdo = sys.argv[1:]
    root = Path(tempfile.mkdtemp(prefix="wanderer-normal-images-")).resolve()
    home = root / "home"
    left = home / "left"
    right = home / "right"
    for directory in [left, right, *(root / name for name in ("config", "cache", "data", "run"))]:
        directory.mkdir(parents=True, mode=0o700)
    for n in range(90):
        if n == 1:
            (left / "Left001.jpg").write_bytes(b"Not a JPEG. The admitted decode must fail.")
        elif n < 9 or n in (40, 45, 50):
            colors = {
                0: ((248, 5, 8), (3, 10, 248)),
                7: ((249, 3, 249), (2, 237, 245)),
            }.get(n, ((9, 245, 24), (247, 242, 1)))
            photo(left / f"Left{n:03}.jpg", *colors)
        else:
            (left / f"Left{n:03}.txt").write_text("synthetic")
    photo(right / "Peer001.jpg", (248, 5, 8), (3, 10, 248))
    display = None
    for _ in range(30):
        n = 1800 + secrets.randbelow(1500)
        with socket.socket() as port:
            try:
                port.bind(("127.0.0.1", 6000 + n))
                if not Path(f"/tmp/.X{n}-lock").exists():
                    display = n
                    break
            except OSError:
                continue
    require(display is not None, "no isolated X display slot")
    auth = root / "xauth"
    auth.touch(mode=0o600)
    env = dict(os.environ, DISPLAY=f"127.0.0.1:{display}", XAUTHORITY=str(auth), HOME=str(home),
               XDG_CONFIG_HOME=str(root / "config"), XDG_DATA_HOME=str(root / "data"),
               XDG_CACHE_HOME=str(root / "cache"), XDG_RUNTIME_DIR=str(root / "run"))
    for key in ("WAYLAND_DISPLAY", "WANDERER_FENCE_FIXTURE", "WANDERER_THUMBNAIL_PROBE", "WANDERER_THUMBNAIL_RENDER"):
        env.pop(key, None)
    sp.run([xauth, "-f", str(auth), "add", env["DISPLAY"], ".", secrets.token_hex(16)],
           env=env, timeout=5, check=True)
    watch = SourceWatch([left, right], lifecycle=True)
    server = app = None
    try:
        with (root / "xvfb.log").open("w") as log:
            server = sp.Popen([xvfb, f":{display}", "-noreset", "-nolisten", "local",
                               "-nolisten", "unix", "-listen", "tcp", "-auth", str(auth),
                               "-screen", "0", "1280x900x24"],
                              env=env, stdout=log, stderr=sp.STDOUT)
        def server_ready():
            try:
                with socket.create_connection(("127.0.0.1", 6000 + display), timeout=0.1):
                    return True
            except OSError:
                return False
        wait(server_ready, "private Xvfb did not listen")
        with (root / "browser.log").open("w") as log:
            app = sp.Popen([binary, str(left)], env=env, stdout=log, stderr=sp.STDOUT)
            browser = Browser(xdo, env)
            cases(browser, watch, right)
            browser.shot().save(root / "final.png")
        require(not (root / "config" / "wanderer-gpui").exists(), "action wrote a profile")
        print(f"PASS normal GPUI {surface}: eight original attempts, failed-source refill, ordered observed access cycles and viewport reset ({root})")
    except BaseException:
        print(f"Evidence: {root}", file=sys.stderr)
        if app is not None and app.poll() is None:
            try:
                browser.shot().save(root / "failure.png")
            except Exception:
                pass
        raise
    finally:
        watch.close()
        for process in (app, server):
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

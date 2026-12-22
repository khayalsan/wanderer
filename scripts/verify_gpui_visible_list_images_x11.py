#!/usr/bin/env python3
"""Independent normal-binary List preview proof on private synthetic Xvfb."""

import io
from pathlib import Path
import re
import subprocess as sp
import time

from PIL import ImageChops

from verify_gpui_visible_images_x11 import drained_cycles, main, require, wait

IDLE = "Preview visible images"
ACTIVE = "Hide image previews"
INITIAL = {f"Left{n:03}.jpg".encode() for n in range(8)}


def colors(shot, channel):
    coords = []
    for y in range(125, shot.height - 45):
        for x in range(12, shot.width - 12):
            r, g, b = shot.getpixel((x, y))
            match channel:
                case "red":
                    match = r >= 212 and g <= 30 and b <= 30
                case "blue":
                    match = r <= 30 and g <= 35 and b >= 211
                case "magenta":
                    match = r >= 217 and g <= 28 and b >= 217
                case _:
                    raise ValueError(channel)
            if match:
                coords.append((x, y))
    return coords


def rendered(browser, hue="red"):
    return colors(browser.shot(), hue)


def body_text(shot, crop):
    area = shot.crop(crop)
    raw = io.BytesIO()
    area.resize((area.width * 2, area.height * 2)).save(raw, format="PNG")
    return re.sub(r"\s+", "", sp.run(
        ["tesseract", "stdin", "stdout", "--psm", "11"], input=raw.getvalue(),
        check=True, capture_output=True, timeout=8,
    ).stdout.decode()).lower().replace("o", "0")


def line_center(coords):
    return (min(y for _, y in coords) + max(y for _, y in coords)) // 2


def await_idle(browser, watch, message):
    wait(lambda: browser.footer_label(IDLE), message)
    require(not rendered(browser) and watch.checked_events() == [], message)


def activate(browser, watch, expected=INITIAL):
    browser.click_preview()
    drained_cycles(watch, expected)
    wait(lambda: browser.footer_label(ACTIVE), "normal List opt-in did not stay active")
    return wait(lambda: (shot if colors(shot := browser.shot(), "red") else None),
                "settled List batch did not paint the red image")


def run_list(browser, watch, right):
    browser.key("ctrl+1")
    wait(lambda: browser.footer_label(IDLE), "normal List action absent")
    baseline = browser.shot()
    require("left008" in body_text(baseline, (0, 120, baseline.width, baseline.height - 55)),
            "ninth fully visible List row unverified; cap case would be vacuous")
    require(watch.checked_events() == [] and not colors(baseline, "red"),
            "List default or measurement opened/painted image data")

    shot = activate(browser, watch)
    red, blue = colors(shot, "red"), colors(shot, "blue")
    complete = wait(lambda: (frame if colors(frame := browser.shot(), "magenta") else None),
                    "eighth List image did not paint after corrupt second source")
    later = colors(complete, "magenta")
    # Preserve an actual settled Preview frame separately from the final off
    # state. This path is inside the runner's synthetic disposable root.
    complete.save(Path(browser.env["XDG_RUNTIME_DIR"]).parent / "list-previews.png")
    joined = red + blue
    minx, maxx = min(x for x, _ in joined), max(x for x, _ in joined)
    top, bottom = min(y for _, y in joined), max(y for _, y in joined)
    require(red and blue and max(y for _, y in red) < min(y for _, y in blue),
            "independent List EXIF orientation proof failed")
    require(2 <= maxx - minx < 16 and 7 <= bottom - top < 16,
            ("raster exceeded fixed List well", (minx, maxx, top, bottom)))
    require(set(x for x, _ in later) == set(x for x, _ in red) and
            line_center(later) - line_center(red) == 7 * 36,
            "eighth raster did not remain in the same List glyph column")
    center = (top + bottom) // 2
    failed_well = (minx - 8, center + 36 - 11, maxx + 9, center + 36 + 12)
    require(shot.crop(failed_well).tobytes() == baseline.crop(failed_well).tobytes(),
            "corrupt List source replaced the ordinary glyph")
    body_outside_icons = (maxx + 14, center - 16, shot.width - 24, center + 7 * 36 + 17)
    require(ImageChops.difference(shot.crop(body_outside_icons),
                                 baseline.crop(body_outside_icons)).getbbox() is None,
            "raster changed List names/columns/rows outside the glyph wells")

    for y in (center + 14, center + 66, center + 113):
        browser.x("mousemove", "--window", browser.window, maxx + 50, y)
        time.sleep(0.08)
        browser.shot()
    require(watch.checked_events() == [], "repaints re-opened settled List sources")
    browser.click_preview(False)
    await_idle(browser, watch, "Hide did not restore default List glyphs")

    browser.scroll(5, 1)
    browser.click_preview()
    partial = {f"Left{n:03}.jpg".encode() for n in range(2, 9)}
    drained_cycles(watch, partial)
    require(not rendered(browser), "clipped leading List row received an image")
    browser.scroll(4, 1)
    await_idle(browser, watch, "return to fully visible original rows replayed List work")

    # Move the source that UniformList measures by default far offscreen.
    # These are the only image candidates in the middle of this fixture.
    browser.scroll(5, 19)
    image_set = {b"Left040.jpg", b"Left045.jpg", b"Left050.jpg"}
    require(watch.checked_events() == [], "off List scrolling opened data")
    browser.click_preview()
    touched = set(wait(watch.checked_events, "explicit scrolled List request read no source"))
    time.sleep(0.35)
    touched |= set(watch.checked_events())
    require(0 < len(touched) <= 3 and touched <= image_set and not rendered(browser),
            ("measurement-only/offscreen List source was accessed", touched))
    browser.scroll(4, 35)
    await_idle(browser, watch, "scrolling back reactivated the List preview")

    activate(browser, watch)
    browser.key("ctrl+2", "ctrl+1")
    await_idle(browser, watch, "rapid List/Grid/List roundtrip replayed a List batch")

    activate(browser, watch)
    browser.key("ctrl+f")
    browser.x("type", "NoImageWillMatch")
    browser.key("Return")
    wait(lambda: not rendered(browser), "Find left stale List pixels")
    require(watch.checked_events() == [], "Find implicitly opened data")
    browser.key("ctrl+f", "ctrl+a", "BackSpace", "Return")
    await_idle(browser, watch, "Find roundtrip replayed List work")

    activate(browser, watch)
    browser.key("ctrl+b")
    await_idle(browser, watch, "Places toggle retained the old List scope")
    browser.key("ctrl+b")
    await_idle(browser, watch, "Places roundtrip replayed List work")

    activate(browser, watch)
    browser.x("windowsize", "--sync", browser.window, 1010, 690)
    await_idle(browser, watch, "resizing retained the old List scope")

    activate(browser, watch)
    before_terminal = wait(lambda: browser.footer_label(ACTIVE), "old List footer missing")
    browser.key("ctrl+grave")
    upper_footer = wait(lambda: browser.recognized(IDLE, lambda w,h: (0,h//2,w,h-85)),
                        "Terminal did not move the actual List footer")
    require(upper_footer[1] < before_terminal[1] - 80, "incorrect actual Terminal geometry")
    require(not rendered(browser) and watch.checked_events() == [],
            "Terminal geometry retained old List pictures or refilled")
    browser.x("mousemove", "--window", browser.window, 960, 21, "click", 1)
    await_idle(browser, watch, "Terminal same-geometry roundtrip reactivated List work")

    # Split is an ordinary Browser action. Navigate the peer deliberately
    # before observing its untouched file-body pixel crop.
    browser.key("ctrl+shift+F6", "F6", "ctrl+l", "ctrl+a")
    browser.x("type", str(right))
    browser.key("Return")
    wait(lambda: "peer001" in body_text(browser.shot(), (493, 180, 820, 460)),
         "independently unverified peer List fixture")
    browser.key("F6")
    wait(lambda: browser.pane_footer(IDLE, "left"), "active left List control absent")
    peer_box = (516, 179, 800, 590)
    peer = browser.shot().crop(peer_box).tobytes()
    browser.click_preview(pane="left")
    drained_cycles(watch, INITIAL)
    require(max(x for x, _ in wait(lambda: rendered(browser), "left List previews absent")) < 505,
            "left List activation painted the peer")
    require(browser.shot().crop(peer_box).tobytes() == peer, "inactive peer body pixels changed")
    browser.key("F6")
    await_idle(browser, watch, "pane activation retained another List pane's pictures")
    browser.click_preview(pane="right")
    drained_cycles(watch, {b"Peer001.jpg"})
    require(min(x for x, _ in wait(lambda: rendered(browser), "right List previews absent")) >= 505,
            "right List activation painted the peer")
    # The right pane has one file and real empty virtual-body space below
    # it. Drag in that space, not on a row, to paint a selection rectangle.
    drag_crop = (716, 378, 767, 411)
    initial_drag = browser.shot().crop(drag_crop).tobytes()
    browser.x("mousemove", "--window", browser.window, 695, 359, "mousedown", 1)
    try:
        browser.x("mousemove", "--window", browser.window, 790, 438)
        wait(lambda: browser.shot().crop(drag_crop).tobytes() != initial_drag,
             "List marquee was not actually visible during drag")
        wait(lambda: not rendered(browser), "List preview survived a live selection overlay")
        require(watch.checked_events() == [], "marquee started a List refill")
    finally:
        browser.x("mouseup", 1)
    await_idle(browser, watch, "ending the selection overlay replayed List work")
    browser.key("F6")
    await_idle(browser, watch, "pane roundtrip replayed List work")

    activate(browser, watch)
    browser.key("ctrl+t", "ctrl+shift+Tab")
    await_idle(browser, watch, "tab ABA replayed List work")

    activate(browser, watch)
    foreign = sp.Popen(["xmessage", "-name", "ListThumbnailFocusWitness", "-geometry", "100x55+0+0",
                        "Focus witness"], env=browser.env, stdout=sp.DEVNULL, stderr=sp.DEVNULL)
    try:
        witness = wait(lambda: browser.x("search", "--onlyvisible", "--class", "[Xx]message", allow_failure=True)
                       .stdout.strip().splitlines(), "private focus witness not visible")[0]
        browser.x("windowfocus", "--sync", witness)
        time.sleep(0.25)
        browser.x("windowfocus", "--sync", browser.window)
        await_idle(browser, watch, "X11 focus roundtrip replayed List work")
    finally:
        foreign.terminate()
        foreign.wait(timeout=6)


if __name__ == "__main__":
    main(run_list, "List")

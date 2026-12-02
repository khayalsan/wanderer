"""Drive a real Tauri window via tauri-driver and an ephemeral synthetic fixture.

Linux CI runs this under Xvfb. Windows CI passes the installed NSIS executable.
No browser or IPC mock is used here.
"""

import base64
import json
import os
import signal
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request
from pathlib import Path

SERVER = "http://127.0.0.1:4444"
ELEMENT_KEY = "element-6066-11e4-a52e-4f735466cecf"


def web_request(method, path, payload=None, timeout=10):
    body = json.dumps(payload).encode() if payload is not None else None
    request = urllib.request.Request(
        SERVER + path, data=body, method=method,
        headers={"Content-Type": "application/json"},
    )
    # Loopback traffic must not pass through a CI proxy.
    try:
        with urllib.request.build_opener(urllib.request.ProxyHandler({})).open(request, timeout=timeout) as response:
            return json.load(response).get("value")
    except urllib.error.HTTPError as error:
        details = error.read().decode("utf-8", errors="replace")[:2000]
        raise RuntimeError(f"WebDriver {method} {path} returned HTTP {error.code}: {details}") from error


def wait_for(predicate, description, seconds=25):
    until = time.monotonic() + seconds
    last_error = None
    while time.monotonic() < until:
        try:
            result = predicate()
            if result:
                return result
        except (urllib.error.URLError, KeyError, ValueError, RuntimeError) as error:
            last_error = error
        time.sleep(0.2)
    raise AssertionError(f"Timed out waiting for {description}: {last_error}")


def find(session, selector):
    return web_request("POST", f"/session/{session}/element", {"using": "css selector", "value": selector})[ELEMENT_KEY]


def text(session, selector):
    element = find(session, selector)
    return web_request("GET", f"/session/{session}/element/{element}/text")

def attribute(session, selector, name):
    element = find(session, selector)
    return web_request("GET", f"/session/{session}/element/{element}/attribute/{name}")


def click(session, selector):
    element = find(session, selector)
    web_request("POST", f"/session/{session}/element/{element}/click", {})
    return element


def key(session, element, value):
    web_request("POST", f"/session/{session}/element/{element}/value", {"text": value})

def stop_driver(driver):
    if os.name == "nt":
        subprocess.run(["taskkill", "/PID", str(driver.pid), "/T", "/F"],
                       capture_output=True, check=False)
        try:
            driver.wait(timeout=5)
        except subprocess.TimeoutExpired:
            driver.kill()
            driver.wait(timeout=5)
        return
    try:
        os.killpg(driver.pid, signal.SIGTERM)
    except ProcessLookupError:
        pass
    try:
        driver.wait(timeout=5)
    except subprocess.TimeoutExpired:
        try:
            os.killpg(driver.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        driver.wait(timeout=5)


def main(binary):
    if not binary.is_file():
        raise FileNotFoundError(binary)
    with tempfile.TemporaryDirectory(prefix="WandererFixture-", dir=Path.home()) as directory:
        fixture = Path(directory)
        studio = fixture / "Studio"
        studio.mkdir()
        (studio / "fixture-note.txt").write_text("Synthetic native navigation fixture.\n")
        # Inherit CI logs instead of piping output: the launched app may keep the
        # driver's stdout fd open after the driver exits.
        driver_command = ["tauri-driver"]
        if os.environ.get("WANDERER_NATIVE_DRIVER"):
            driver_command += ["--native-driver", os.environ["WANDERER_NATIVE_DRIVER"]]
        driver = subprocess.Popen(driver_command, start_new_session=True)
        session = None
        try:
            wait_for(lambda: web_request("GET", "/status"), "tauri-driver readiness")
            print("Opening native WebDriver session", flush=True)
            result = web_request("POST", "/session", {
                "capabilities": {"alwaysMatch": {
                    "browserName": "wry",
                    "tauri:options": {"application": str(binary)},
                }}
            }, timeout=90)
            session = result["sessionId"]
            print("Native WebDriver session opened", flush=True)
            wait_for(lambda: text(session, ".content-kicker") == "LOCAL FILES", "native file canvas")
            print("Native file canvas rendered", flush=True)
            fixture_selector = f'.file-item[aria-label^="{fixture.name}, Folder"]'
            wait_for(lambda: find(session, fixture_selector), "synthetic folder in native home listing")
            key(session, click(session, fixture_selector), "\ue007")  # Enter opens selected folder.
            wait_for(lambda: text(session, "h1") == fixture.name, "synthetic fixture folder")
            print("Opened synthetic home fixture", flush=True)
            studio_selector = '.file-item[aria-label="Studio, Folder"]'
            key(session, click(session, studio_selector), "\ue007")
            wait_for(lambda: text(session, "h1") == "Studio", "nested folder")
            print("Opened nested synthetic folder", flush=True)
            click(session, '.file-item[aria-label="fixture-note.txt, TXT file"]')
            wait_for(lambda: text(session, ".inspector h2") == "fixture-note.txt", "native metadata inspector")
            print("Inspected synthetic file", flush=True)
            screenshot = web_request("GET", f"/session/{session}/screenshot")
            Path("native-fixture.png").write_bytes(base64.b64decode(screenshot))
            click(session, ".settings-button")
            wait_for(lambda: text(session, ".settings-header h2") == "Appearance", "native Appearance settings")
            click(session, ".theme-option:nth-child(5)")  # Lagoon
            click(session, ".islands-setting")
            wait_for(lambda: attribute(session, ".app-shell", "data-theme") == "lagoon" and attribute(session, ".app-shell", "data-islands") == "true", "live native Appearance")
            click(session, ".settings-header .icon-button")
            wait_for(lambda: text(session, ".inspector h2") == "fixture-note.txt", "selection after Appearance change")
            screenshot = web_request("GET", f"/session/{session}/screenshot")
            Path("native-appearance.png").write_bytes(base64.b64decode(screenshot))
            print("Native theme and Islands switched without losing the selected file", flush=True)

            web_request("DELETE", f"/session/{session}")
            session = None
            stop_driver(driver)  # End the app process as well as the WebDriver session.
            driver = subprocess.Popen(driver_command, start_new_session=True)
            wait_for(lambda: web_request("GET", "/status"), "restarted tauri-driver readiness")
            result = web_request("POST", "/session", {
                "capabilities": {"alwaysMatch": {
                    "browserName": "wry",
                    "tauri:options": {"application": str(binary)},
                }}
            }, timeout=90)
            session = result["sessionId"]
            wait_for(lambda: text(session, ".content-kicker") == "LOCAL FILES", "relaunched native file canvas")
            wait_for(lambda: attribute(session, ".app-shell", "data-theme") == "lagoon" and attribute(session, ".app-shell", "data-islands") == "true", "Appearance after native relaunch")
            print("PASS: real Tauri window browsed an ephemeral fixture, switched Appearance, and retained it after app relaunch", flush=True)
        finally:
            if session:
                try:
                    web_request("DELETE", f"/session/{session}")
                except Exception:
                    pass
            stop_driver(driver)


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit("Usage: python3 scripts/verify_native.py /absolute/path/to/wanderer")
    main(Path(sys.argv[1]).resolve())

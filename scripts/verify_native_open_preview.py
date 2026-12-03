"""Exercise real Linux Tauri preview and OS file handoff with synthetic home data."""

import base64
import os
import subprocess
import sys
import tempfile
from pathlib import Path

from verify_native import click, find, key, stop_driver, text, wait_for, web_request


def main(binary: Path):
    if not binary.is_file():
        raise FileNotFoundError(binary)
    with tempfile.TemporaryDirectory(prefix="WandererPreview-", dir=Path.home()) as directory:
        fixture = Path(directory)
        studio = fixture / "Studio"
        studio.mkdir()
        note = studio / "notes élan & ideas.txt"
        markup = "<script>alert('inert')</script>\nSynthetic native preview.\n"
        note.write_text(markup)
        (studio / "large.md").write_bytes(b"a" * (64 * 1024 + 1))
        (studio / "run.sh").write_text("#!/bin/sh\nexit 0\n")

        # Intercept the platform launcher while still exercising the app's real
        # Rust command and OS handoff. No external editor or user file is opened.
        launcher = fixture / "test-bin"
        launcher.mkdir()
        stub = launcher / "xdg-open"
        stub.write_text('#!/bin/sh\nprintf "%s" "$1" > "$WANDERER_OPEN_RECEIPT"\n')
        stub.chmod(0o755)
        receipt = fixture / "open-receipt.txt"
        environment = os.environ.copy()
        environment["PATH"] = f"{launcher}{os.pathsep}{environment['PATH']}"
        environment["WANDERER_OPEN_RECEIPT"] = str(receipt)

        driver = subprocess.Popen(["tauri-driver"], env=environment, start_new_session=True)
        session = None
        try:
            wait_for(lambda: web_request("GET", "/status"), "tauri-driver readiness")
            result = web_request("POST", "/session", {
                "capabilities": {"alwaysMatch": {
                    "browserName": "wry",
                    "tauri:options": {"application": str(binary)},
                }}
            }, timeout=90)
            session = result["sessionId"]
            fixture_selector = f'.file-item[aria-label^="{fixture.name}, Folder"]'
            wait_for(lambda: find(session, fixture_selector), "synthetic preview fixture")
            key(session, click(session, fixture_selector), "\ue007")
            wait_for(lambda: text(session, "h1") == fixture.name, "fixture folder")
            key(session, click(session, '.file-item[aria-label="Studio, Folder"]'), "\ue007")
            wait_for(lambda: text(session, "h1") == "Studio", "nested synthetic folder")

            click(session, '.file-item[aria-label="notes élan & ideas.txt, TXT file"]')
            click(session, ".file-action.primary")
            wait_for(lambda: "<script>alert('inert')</script>" in text(session, ".quick-preview-text"), "literal markup text preview")
            assert not web_request("POST", f"/session/{session}/elements", {"using": "css selector", "value": ".quick-preview-text script"})
            screenshot = web_request("GET", f"/session/{session}/screenshot")
            Path("native-preview.png").write_bytes(base64.b64decode(screenshot))
            click(session, ".preview-close")
            wait_for(lambda: text(session, "h1") == "Studio" and text(session, ".inspector h2") == note.name, "folder and selection after preview")
            focused = web_request("POST", f"/session/{session}/execute/sync", {
                "script": "return document.activeElement?.textContent?.trim()", "args": [],
            })
            assert focused.startswith("Quick Preview"), focused

            click(session, ".file-action:not(.primary)")
            wait_for(lambda: receipt.is_file(), "OS handoff receipt")
            assert receipt.read_text() == str(note.resolve())
            assert text(session, "h1") == "Studio" and text(session, ".inspector h2") == note.name
            print("PASS: OS handoff received the exact synthetic non-ASCII path", flush=True)

            click(session, '.file-item[aria-label="large.md, MD file"]')
            click(session, ".file-action.primary")
            wait_for(lambda: "first 64 KB" in text(session, ".quick-preview-limit"), "bounded excerpt state")
            assert len(text(session, ".quick-preview-text")) == 64 * 1024
            click(session, ".preview-close")
            click(session, '.file-item[aria-label="run.sh, SH file"]')
            click(session, ".file-action:not(.primary)")
            wait_for(lambda: "cannot open" in text(session, ".file-action-error"), "blocked script handoff")
            assert receipt.read_text() == str(note.resolve())
            print("PASS: real Tauri preview escaped markup, bounded reading, restored focus, and blocked script opening", flush=True)
        finally:
            if session:
                try:
                    web_request("DELETE", f"/session/{session}")
                except Exception:
                    pass
            stop_driver(driver)


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit("Usage: python3 scripts/verify_native_open_preview.py /absolute/path/to/wanderer")
    main(Path(sys.argv[1]).resolve())

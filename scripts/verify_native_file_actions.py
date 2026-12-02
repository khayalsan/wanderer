"""Exercise scoped file actions in a real Tauri window and a synthetic home fixture."""
import base64
import os
import subprocess
import sys
import tempfile
from pathlib import Path
from verify_native import attribute, click, find, key, stop_driver, text, wait_for, web_request


def replace_text(session, selector, value):
    element = find(session, selector)
    web_request("POST", f"/session/{session}/element/{element}/clear", {})
    key(session, element, value)


def main(binary):
    if not binary.is_file():
        raise FileNotFoundError(binary)
    with tempfile.TemporaryDirectory(prefix="WandererActions-", dir=Path.home()) as directory:
        fixture = Path(directory)
        studio = fixture / "Studio"
        archive = studio / "Archive"
        archive.mkdir(parents=True)
        original = studio / "draft élan.txt"
        original.write_bytes(b"synthetic draft payload")
        collision = studio / "Existing.txt"
        collision.write_bytes(b"existing payload")
        failed = studio / "failed.txt"
        failed.write_bytes(b"safe on failure")
        data_home = fixture / "data-home"
        data_home.mkdir()
        environment = os.environ.copy()
        environment["XDG_DATA_HOME"] = str(data_home)
        driver = subprocess.Popen(["tauri-driver"], env=environment, start_new_session=True)
        session = None
        try:
            wait_for(lambda: web_request("GET", "/status"), "tauri-driver readiness")
            result = web_request("POST", "/session", {
                "capabilities": {"alwaysMatch": {
                    "browserName": "wry", "tauri:options": {"application": str(binary)},
                }}
            }, timeout=90)
            session = result["sessionId"]
            wait_for(lambda: find(session, f'.file-item[aria-label^="{fixture.name}, Folder"]'), "synthetic fixture")
            key(session, click(session, f'.file-item[aria-label^="{fixture.name}, Folder"]'), "\ue007")
            wait_for(lambda: text(session, "h1") == fixture.name, "fixture folder")
            key(session, click(session, '.file-item[aria-label="Studio, Folder"]'), "\ue007")
            wait_for(lambda: text(session, "h1") == "Studio", "Studio folder")
            click(session, '.file-item[aria-label="draft élan.txt, TXT file"]')
            wait_for(lambda: find(session, '.file-action-pair button:first-child'), "available Rename action")
            replace_text(session, '.search-box input', 'txt')
            click(session, '.file-item[aria-label="draft élan.txt, TXT file"]')
            click(session, '.file-action-pair button:first-child')
            replace_text(session, '.action-input', 'Existing.txt')
            click(session, '.action-submit')
            wait_for(lambda: "already exists" in text(session, ".action-error"), "collision error")
            assert collision.read_bytes() == b"existing payload"
            assert original.read_bytes() == b"synthetic draft payload"
            replace_text(session, '.action-input', 'revised élan.txt')
            click(session, '.action-submit')
            renamed = studio / 'revised élan.txt'
            wait_for(lambda: renamed.is_file(), "renamed synthetic file")
            assert renamed.read_bytes() == b"synthetic draft payload" and not original.exists()
            wait_for(lambda: text(session, ".inspector h2") == renamed.name, "selection after rename")
            assert web_request("POST", f"/session/{session}/execute/sync", {
                "script": "return document.querySelector('.search-box input').value", "args": [],
            }) == "txt"
            click(session, '.file-action-pair button:last-child')
            wait_for(lambda: text(session, '#action-title') == "Move file", "move dialog")
            click(session, '.destination-row[data-folder-name="Archive"]')
            try:
                wait_for(lambda: attribute(session, '.destination-path', 'title') == str(archive), "chosen Archive folder")
            except AssertionError:
                print("Move picker title:", attribute(session, '.destination-path', 'title'), flush=True)
                print("Move picker DOM:", web_request("POST", f"/session/{session}/execute/sync", {
                    "script": "return {path: document.querySelector('.destination-path')?.textContent, rows: [...document.querySelectorAll('.destination-row')].map(x => x.textContent), error: document.querySelector('.action-error')?.textContent}", "args": [],
                }), flush=True)
                try:
                    print("Move picker error:", text(session, '.action-error'), flush=True)
                except Exception:
                    pass
                raise
            click(session, '.action-submit')
            moved = archive / renamed.name
            wait_for(lambda: moved.is_file(), "moved synthetic file")
            assert moved.read_bytes() == b"synthetic draft payload" and not renamed.exists()
            assert text(session, 'h1') == "Studio"
            screenshot = web_request("GET", f"/session/{session}/screenshot")
            Path("native-actions-move.png").write_bytes(base64.b64decode(screenshot))
            click(session, '.file-item[aria-label="failed.txt, TXT file"]')
            click(session, '.trash-action')
            wait_for(lambda: text(session, '#action-title') == "Move to Trash", "Trash confirmation")
            screenshot = web_request("GET", f"/session/{session}/screenshot")
            Path("native-actions-trash-confirm.png").write_bytes(base64.b64decode(screenshot))
            click(session, '.action-submit')
            wait_for(lambda: "System Trash is unavailable" in text(session, '.action-error'), "Trash failure")
            assert failed.read_bytes() == b"safe on failure"
            (data_home / "Trash" / "files").mkdir(parents=True)
            (data_home / "Trash" / "info").mkdir()
            (data_home / "Trash").chmod(0o700)
            click(session, '.action-submit')
            wait_for(lambda: not failed.exists(), "file moved to system Trash")
            info = list((data_home / "Trash" / "info").glob("*.trashinfo"))
            assert len(info) == 1
            assert "failed.txt" in info[0].read_text()
            assert text(session, 'h1') == "Studio"
            assert web_request("POST", f"/session/{session}/execute/sync", {
                "script": "return document.querySelector('.search-box input').value", "args": [],
            }) == "txt"
            print("PASS: native rename, collision, same-volume move, Trash confirmation, failed-Trash survival, and system Trash receipt", flush=True)
        finally:
            if session:
                try:
                    web_request("DELETE", f"/session/{session}")
                except Exception:
                    pass
            stop_driver(driver)


if __name__ == "__main__":
    if len(sys.argv) != 2:
        raise SystemExit("Usage: python3 scripts/verify_native_file_actions.py /absolute/path/to/wanderer")
    main(Path(sys.argv[1]).resolve())

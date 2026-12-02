"""Drive batch actions in the real Linux Tauri window using an isolated synthetic home fixture."""
import base64
import os
import subprocess
import sys
import tempfile
from pathlib import Path
from verify_native import attribute, click, find, key, stop_driver, text, wait_for, web_request


def modifier_click(session, selector):
    script = "const item = document.querySelector(arguments[0]); if (!item) throw Error('missing fixture item'); item.dispatchEvent(new MouseEvent('click', {bubbles: true, ctrlKey: true}));"
    web_request("POST", f"/session/{session}/execute/sync", {"script": script, "args": [selector]})


def main(binary):
    with tempfile.TemporaryDirectory(prefix="WandererBatch-", dir=Path.home()) as directory:
        fixture = Path(directory)
        studio = fixture / "Studio"
        archive = studio / "Archive"
        archive.mkdir(parents=True)
        original = {"one.txt": b"one synthetic payload", "Existing.txt": b"original collision payload", "three.txt": b"three synthetic payload"}
        for name, payload in original.items(): (studio / name).write_bytes(payload)
        (archive / "Existing.txt").write_bytes(b"destination collision payload")
        data_home = fixture / "data-home"
        data_home.mkdir()
        environment = os.environ.copy()
        environment["XDG_DATA_HOME"] = str(data_home)
        driver = subprocess.Popen(["tauri-driver"], env=environment, start_new_session=True)
        session = None
        try:
            wait_for(lambda: web_request("GET", "/status"), "tauri-driver readiness")
            result = web_request("POST", "/session", {"capabilities": {"alwaysMatch": {"browserName": "wry", "tauri:options": {"application": str(binary)}}}}, timeout=90)
            session = result["sessionId"]
            wait_for(lambda: find(session, f'.file-item[aria-label^="{fixture.name}, Folder"]'), "fixture folder")
            key(session, click(session, f'.file-item[aria-label^="{fixture.name}, Folder"]'), "\ue007")
            key(session, click(session, '.file-item[aria-label="Studio, Folder"]'), "\ue007")
            wait_for(lambda: text(session, "h1") == "Studio", "Studio folder")
            click(session, '.file-item[aria-label="one.txt, TXT file"]')
            modifier_click(session, '.file-item[aria-label="Existing.txt, TXT file"]')
            modifier_click(session, '.file-item[aria-label="three.txt, TXT file"]')
            wait_for(lambda: text(session, '.multi-details h2') == '3 items selected', 'three selected files')
            click(session, '.multi-details .file-action.primary')
            wait_for(lambda: text(session, '#action-title') == 'Move files', 'batch Move dialog')
            click(session, '.destination-row[data-folder-name="Archive"]')
            try:
                wait_for(lambda: attribute(session, '.destination-path', 'title') == str(archive), 'Archive target')
            except AssertionError:
                print('Batch destination DOM:', web_request('POST', f'/session/{session}/execute/sync', {
                    'script': "return {path: document.querySelector('.destination-path')?.textContent, title: document.querySelector('.destination-path')?.title, rows: [...document.querySelectorAll('.destination-row')].map(x => x.textContent), error: document.querySelector('.action-error')?.textContent}",
                    'args': [],
                }), flush=True)
                raise
            click(session, '.action-submit')
            wait_for(lambda: '2 of 3 completed' in text(session, '.action-description'), 'complete batch results')
            assert (archive / 'one.txt').read_bytes() == original['one.txt']
            assert (archive / 'three.txt').read_bytes() == original['three.txt']
            assert (archive / 'Existing.txt').read_bytes() == b'destination collision payload'
            assert (studio / 'Existing.txt').read_bytes() == original['Existing.txt']
            assert not (studio / 'one.txt').exists() and not (studio / 'three.txt').exists()
            assert 'already exists' in text(session, '.action-results')
            assert web_request('POST', f'/session/{session}/execute/sync', {'script': "return document.querySelectorAll('.file-item[aria-selected=true]').length", 'args': []}) == 1
            Path('native-batch-results.png').write_bytes(base64.b64decode(web_request('GET', f'/session/{session}/screenshot')))
            click(session, '.action-cancel')
            print('PASS: native Linux batch Move, no-overwrite collision, original bytes, and failed-item selection', flush=True)
        finally:
            if session:
                try: web_request('DELETE', f'/session/{session}')
                except Exception: pass
            stop_driver(driver)


if __name__ == '__main__':
    if len(sys.argv) != 2: raise SystemExit('Usage: verify_native_batch.py /absolute/path/to/wanderer')
    main(Path(sys.argv[1]).resolve())

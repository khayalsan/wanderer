"""Exercise sorting and keyboard navigation in Tauri with synthetic home files."""
import os
import subprocess
import sys
import tempfile
from pathlib import Path

from verify_native import attribute, click, find, key, stop_driver, text, wait_for, web_request


def names(session):
    return web_request('POST', f'/session/{session}/execute/sync', {
        'script': 'return [...document.querySelectorAll(".file-item .file-name")].map(node => node.textContent)',
        'args': [],
    })


def sort_key(session):
    return web_request('POST', f'/session/{session}/execute/sync', {
        'script': 'return document.querySelector(".sort-select select").value', 'args': [],
    })


def main(binary):
    with tempfile.TemporaryDirectory(prefix='WandererSort-', dir=Path.home()) as directory:
        fixture = Path(directory)
        (fixture / 'Alpha').mkdir()
        (fixture / 'Bravo').mkdir()
        (fixture / 'small.txt').write_bytes(b'one')
        (fixture / 'large.txt').write_bytes(b'larger synthetic content')
        driver = subprocess.Popen(['tauri-driver'], env=os.environ.copy(), start_new_session=True)
        session = None
        try:
            wait_for(lambda: web_request('GET', '/status'), 'driver readiness')
            session = web_request('POST', '/session', {
                'capabilities': {'alwaysMatch': {'browserName': 'wry', 'tauri:options': {'application': str(binary)}}}
            }, timeout=90)['sessionId']
            selector = f'.file-item[aria-label^="{fixture.name}, Folder"]'
            wait_for(lambda: find(session, selector), 'synthetic folder')
            key(session, click(session, selector), '\ue007')
            wait_for(lambda: text(session, 'h1') == fixture.name, 'fixture folder')
            assert names(session) == ['Alpha', 'Bravo', 'large.txt', 'small.txt']
            click(session, '.sort-column[aria-label="Sort by Size"]')
            wait_for(lambda: names(session) == ['Alpha', 'Bravo', 'small.txt', 'large.txt'], 'size sort')
            click(session, '.file-item[aria-label="small.txt, TXT file"]')
            click(session, '.sort-column[aria-label="Sort by Name"]')
            wait_for(lambda: names(session) == ['Alpha', 'Bravo', 'large.txt', 'small.txt'], 'name sort')
            assert attribute(session, '.file-item[aria-label="small.txt, TXT file"]', 'aria-selected') == 'true'
            key(session, click(session, '.file-item[aria-label="Alpha, Folder"]'), 's')
            wait_for(lambda: attribute(session, '.file-item[aria-label="small.txt, TXT file"]', 'aria-selected') == 'true', 'typeahead')
            click(session, '.sort-column[aria-label="Sort by Size"]')
            click(session, '.tab-new')
            wait_for(lambda: text(session, 'h1') == Path.home().name, 'second tab')
            assert sort_key(session) == 'name'
            click(session, '.tab-shell:first-child [role="tab"]')
            wait_for(lambda: text(session, 'h1') == fixture.name, 'first tab restored')
            assert sort_key(session) == 'size'
            assert attribute(session, '.file-item[aria-label="small.txt, TXT file"]', 'aria-selected') == 'true'
            print('PASS: native sorting, selection, typeahead and tab restoration with synthetic files', flush=True)
        finally:
            if session:
                try: web_request('DELETE', f'/session/{session}')
                except Exception: pass
            stop_driver(driver)


if __name__ == '__main__':
    if len(sys.argv) != 2: raise SystemExit('Usage: verify_native_sort_keyboard.py /absolute/path/to/wanderer')
    main(Path(sys.argv[1]).resolve())

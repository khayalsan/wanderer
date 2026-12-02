"""Exercise tabs through a real Tauri window and an isolated synthetic home fixture."""
import os
import subprocess
import sys
import tempfile
from pathlib import Path
from verify_native import click, find, key, stop_driver, text, wait_for, web_request


def main(binary):
    with tempfile.TemporaryDirectory(prefix='WandererTabs-', dir=Path.home()) as directory:
        fixture=Path(directory)
        (fixture/'Studio').mkdir()
        (fixture/'Archive').mkdir()
        driver=subprocess.Popen(['tauri-driver'], env=os.environ.copy(), start_new_session=True)
        session=None
        try:
            wait_for(lambda: web_request('GET','/status'),'driver readiness')
            result=web_request('POST','/session',{'capabilities':{'alwaysMatch':{'browserName':'wry','tauri:options':{'application':str(binary)}}}},timeout=90)
            session=result['sessionId']
            wait_for(lambda: find(session, f'.file-item[aria-label^="{fixture.name}, Folder"]'),'synthetic fixture')
            key(session, click(session, f'.file-item[aria-label^="{fixture.name}, Folder"]'), '\ue007')
            wait_for(lambda: text(session,'h1')==fixture.name,'fixture home')
            key(session, click(session,'.file-item[aria-label="Studio, Folder"]'),'\ue007')
            wait_for(lambda: text(session,'h1')=='Studio','Studio in first tab')
            click(session,'.tab-new')
            wait_for(lambda: text(session,'h1')==Path.home().name,'new Home tab')
            key(session, click(session, f'.file-item[aria-label^="{fixture.name}, Folder"]'), '\ue007')
            wait_for(lambda: text(session,'h1')==fixture.name,'fixture in second tab')
            key(session, click(session,'.file-item[aria-label="Archive, Folder"]'),'\ue007')
            wait_for(lambda: text(session,'h1')=='Archive','Archive in second tab')
            click(session,'.tab-shell:first-child [role="tab"]')
            wait_for(lambda: text(session,'h1')=='Studio','first tab retained Studio')
            click(session,'.toolbar-leading .icon-button[aria-label^="Back"]')
            wait_for(lambda: text(session,'h1')==fixture.name,'independent Back')
            click(session,'.tab-shell:nth-child(2) [role="tab"]')
            wait_for(lambda: text(session,'h1')=='Archive','second tab retained Archive')
            click(session,'.tab-shell:nth-child(2) .tab-close')
            wait_for(lambda: text(session,'h1')==fixture.name,'closing active tab restored first')
            assert web_request('POST',f'/session/{session}/execute/sync',{'script':'return document.querySelectorAll("[role=tab]").length','args':[]})==1
            print('PASS: native Tauri independent tabs, Back, switch and close with synthetic home',flush=True)
        finally:
            if session:
                try:web_request('DELETE',f'/session/{session}')
                except Exception:pass
            stop_driver(driver)

if __name__=='__main__':
    if len(sys.argv)!=2:raise SystemExit('Usage: verify_native_tabs.py /absolute/path/to/wanderer')
    main(Path(sys.argv[1]).resolve())

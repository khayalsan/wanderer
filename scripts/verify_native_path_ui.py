"""Exercise typed paths and Pins in the real Tauri window with synthetic home data."""
import base64
import json
import os
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from verify_native import attribute, click, find, key, stop_driver, text, wait_for, web_request


def main(binary):
    with tempfile.TemporaryDirectory(prefix='WandererPathUI-', dir=Path.home()) as directory:
        fixture=Path(directory)
        literal=fixture / r'Client\Archive'
        literal.mkdir()
        driver=subprocess.Popen(['tauri-driver'], env=os.environ.copy(), start_new_session=True)
        session=None
        try:
            wait_for(lambda: web_request('GET','/status'),'tauri-driver readiness')
            result=web_request('POST','/session',{'capabilities':{'alwaysMatch':{'browserName':'wry','tauri:options':{'application':str(binary)}}}},timeout=90)
            session=result['sessionId']
            wait_for(lambda: find(session,f'.file-item[aria-label^="{fixture.name}, Folder"]'),'synthetic fixture in home')
            key(session,click(session,f'.file-item[aria-label^="{fixture.name}, Folder"]'),'\ue007')
            wait_for(lambda: text(session,'h1')==fixture.name,'fixture opened')
            click(session,'.path-edit-button')
            field=find(session,'.path-entry input')
            web_request('POST',f'/session/{session}/element/{field}/clear',{})
            key(session,field,r'Client\Archive')
            key(session,field,'\ue007')
            wait_for(lambda: text(session,'h1')==r'Client\Archive','literal backslash path opened')
            def read_ancestors():
                return web_request('POST',f'/session/{session}/execute/sync',{
                    'script':'return [...document.querySelectorAll(".breadcrumbs .crumb")].map(button=>({label:button.textContent,path:button.title}))',
                    'args':[],
                })
            def expected_ancestors():
                items=read_ancestors()
                return items if items and items[-1]['label']==r'Client\Archive' else None
            try:
                ancestors = wait_for(expected_ancestors,'native ancestor label')
            except AssertionError:
                print(f'Observed native ancestors: {read_ancestors()}',flush=True)
                raise
            assert ancestors[-1]=={'label':r'Client\Archive','path':str(literal.resolve())}, ancestors
            wait_for(lambda: web_request('POST',f'/session/{session}/execute/sync',{'script':'return !document.querySelector(".pin-add").disabled','args':[]}), 'pin current folder available')
            click(session,'.pin-add')
            wait_for(lambda: attribute(session,'.pin-place','aria-label')==r'Client\Archive','current folder pinned')
            def saved_pins():
                stored=web_request('POST',f'/session/{session}/execute/sync',{
                    'script':'return localStorage.getItem("wanderer.pins.native.v1")','args':[],
                })
                return json.loads(stored) if stored else []
            assert str(literal.resolve()) in saved_pins(), 'Native pin was not stored locally'
            image=web_request('GET',f'/session/{session}/screenshot')
            Path('native-path-pins.png').write_bytes(base64.b64decode(image))
            time.sleep(1)  # Let WebKit commit its local storage before terminating the process.
            web_request('DELETE',f'/session/{session}')
            session=None
            stop_driver(driver)
            driver=subprocess.Popen(['tauri-driver'], env=os.environ.copy(), start_new_session=True)
            wait_for(lambda: web_request('GET','/status'),'restarted tauri-driver')
            result=web_request('POST','/session',{'capabilities':{'alwaysMatch':{'browserName':'wry','tauri:options':{'application':str(binary)}}}},timeout=90)
            session=result['sessionId']
            wait_for(lambda: text(session,'h1')==Path.home().name,'home after native relaunch')
            print(f'Pin paths after native relaunch: {saved_pins()}',flush=True)
            assert str(literal.resolve()) in saved_pins(), 'Native pin did not persist across relaunch'
            wait_for(lambda: attribute(session,'.pin-place','aria-label')==r'Client\Archive','pin persisted after native relaunch')
            click(session,'.pin-place')
            wait_for(lambda: text(session,'h1')==r'Client\Archive','persisted pin reopened folder')
            click(session,'.place[aria-label="Home"]')
            wait_for(lambda: text(session,'h1')==Path.home().name,'home before removed pin')
            web_request('DELETE',f'/session/{session}')
            session=None
            stop_driver(driver)
            literal.rmdir()
            driver=subprocess.Popen(['tauri-driver'], env=os.environ.copy(), start_new_session=True)
            wait_for(lambda: web_request('GET','/status'),'tauri-driver after offline removal')
            result=web_request('POST','/session',{'capabilities':{'alwaysMatch':{'browserName':'wry','tauri:options':{'application':str(binary)}}}},timeout=90)
            session=result['sessionId']
            wait_for(lambda: text(session,'h1')==Path.home().name,'home after offline removal')
            wait_for(lambda: attribute(session,'.pin-place','aria-label')==r'Client\Archive, unavailable','unavailable pin retains literal label after relaunch')
            click(session,'.pin-place')
            wait_for(lambda: find(session,'.pin-error'),'removed pin error')
            assert text(session,'h1')==Path.home().name
            click(session,'.path-edit-button')
            field=find(session,'.path-entry input')
            web_request('POST',f'/session/{session}/element/{field}/clear',{})
            key(session,field,'Missing folder')
            key(session,field,'\ue007')
            wait_for(lambda: find(session,'.path-entry-error'),'typed path error')
            assert text(session,'h1')==Path.home().name
            key(session,field,'\ue00c')  # Escape closes only the path field.
            wait_for(lambda: not web_request('POST',f'/session/{session}/execute/sync',{'script':'return Boolean(document.querySelector(".path-entry"))','args':[]}), 'path entry closed')
            assert text(session,'h1')==Path.home().name
            print('PASS: native Tauri typed literal backslash path, ancestor target, pin after relaunch, removed pin survival, invalid path and Escape',flush=True)
        finally:
            if session:
                try:web_request('DELETE',f'/session/{session}')
                except Exception:pass
            stop_driver(driver)

if __name__=='__main__':
    if len(sys.argv)!=2:raise SystemExit('Usage: verify_native_path_ui.py /absolute/path/to/wanderer')
    main(Path(sys.argv[1]).resolve())

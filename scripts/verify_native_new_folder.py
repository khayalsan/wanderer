"""Create one synthetic folder through the real Tauri window inside Home."""
import os
import subprocess
import sys
import tempfile
from pathlib import Path
from verify_native import click, find, key, stop_driver, text, wait_for, web_request

def main(binary):
    with tempfile.TemporaryDirectory(prefix='WandererNewFolder-', dir=Path.home()) as directory:
        fixture=Path(directory)
        driver=subprocess.Popen(['tauri-driver'],env=os.environ.copy(),start_new_session=True)
        session=None
        try:
            wait_for(lambda:web_request('GET','/status'),'driver readiness')
            session=web_request('POST','/session',{'capabilities':{'alwaysMatch':{'browserName':'wry','tauri:options':{'application':str(binary)}}}},timeout=90)['sessionId']
            selector=f'.file-item[aria-label^="{fixture.name}, Folder"]'
            wait_for(lambda:find(session,selector),'synthetic fixture')
            key(session,click(session,selector),'\ue007')
            wait_for(lambda:text(session,'h1')==fixture.name,'fixture folder')
            click(session,'.new-folder-button')
            field=find(session,'.action-dialog .action-input')
            key(session,field,'Synthetic Studio')
            click(session,'.action-dialog .action-submit')
            wait_for(lambda:(fixture/'Synthetic Studio').is_dir(),'created folder')
            wait_for(lambda:find(session,'.file-item[aria-label="Synthetic Studio, Folder"]'),'created folder in native listing')
            click(session,'.new-folder-button')
            key(session,find(session,'.action-dialog .action-input'),'Synthetic Studio')
            click(session,'.action-dialog .action-submit')
            wait_for(lambda:'already exists' in text(session,'.action-error'),'collision error')
            assert len(list(fixture.iterdir()))==1
            print('PASS: native New Folder creates a synthetic child and rejects collision',flush=True)
        finally:
            if session:
                try:web_request('DELETE',f'/session/{session}')
                except Exception:pass
            stop_driver(driver)

if __name__=='__main__':
    if len(sys.argv)!=2:raise SystemExit('Usage: verify_native_new_folder.py /absolute/path/to/wanderer')
    main(Path(sys.argv[1]).resolve())

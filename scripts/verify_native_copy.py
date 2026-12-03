"""Copy and duplicate an ephemeral regular file in the real Tauri window."""
import os
import subprocess
import sys
import tempfile
from pathlib import Path
from verify_native import click, find, key, stop_driver, text, wait_for, web_request

def main(binary):
    with tempfile.TemporaryDirectory(prefix='WandererCopy-',dir=Path.home()) as directory:
        fixture=Path(directory)
        (fixture/'memo.txt').write_bytes(b'synthetic copy bytes')
        (fixture/'Target').mkdir()
        driver=subprocess.Popen(['tauri-driver'],env=os.environ.copy(),start_new_session=True)
        session=None
        try:
            wait_for(lambda:web_request('GET','/status'),'driver readiness')
            session=web_request('POST','/session',{'capabilities':{'alwaysMatch':{'browserName':'wry','tauri:options':{'application':str(binary)}}}},timeout=90)['sessionId']
            selector=f'.file-item[aria-label^="{fixture.name}, Folder"]'
            wait_for(lambda:find(session,selector),'synthetic folder')
            key(session,click(session,selector),'\ue007')
            wait_for(lambda:text(session,'h1')==fixture.name,'fixture listing')
            click(session,'.file-item[aria-label="memo.txt, TXT file"]')
            click(session,'.file-actions .file-action-pair:nth-of-type(2) button:first-child')
            wait_for(lambda:text(session,'#action-title')=='Copy file','Copy dialog')
            click(session,'.action-dialog .action-submit')
            wait_for(lambda:'already exists' in text(session,'.action-error'),'collision rejection')
            click(session,'.destination-row[data-folder-name="Target"]')
            wait_for(lambda:'Target' in text(session,'.destination-path'),'destination folder')
            click(session,'.action-dialog .action-submit')
            wait_for(lambda:(fixture/'Target/memo.txt').is_file(),'copy destination')
            assert (fixture/'memo.txt').read_bytes()==b'synthetic copy bytes'
            assert (fixture/'Target/memo.txt').read_bytes()==b'synthetic copy bytes'
            click(session,'.file-item[aria-label="memo.txt, TXT file"]')
            click(session,'.file-actions .file-action-pair:nth-of-type(2) button:nth-child(2)')
            wait_for(lambda:text(session,'#action-title')=='Duplicate file','Duplicate dialog')
            click(session,'.action-dialog .action-submit')
            wait_for(lambda:(fixture/'memo copy.txt').is_file(),'duplicated file')
            assert (fixture/'memo copy.txt').read_bytes()==b'synthetic copy bytes'
            print('PASS: native Copy collision, bytes and Duplicate with synthetic files',flush=True)
        finally:
            if session:
                try:web_request('DELETE',f'/session/{session}')
                except Exception:pass
            stop_driver(driver)

if __name__=='__main__':
    if len(sys.argv)!=2:raise SystemExit('Usage: verify_native_copy.py /absolute/path/to/wanderer')
    main(Path(sys.argv[1]).resolve())

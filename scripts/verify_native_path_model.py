"""Call the read-only path command through a real Tauri window and synthetic home folder."""
import os
import subprocess
import sys
import tempfile
from pathlib import Path
from verify_native import stop_driver, text, wait_for, web_request


def resolve(session, base, value):
    return web_request('POST', f'/session/{session}/execute/async', {
        'script': "const done=arguments[arguments.length-1]; window.__TAURI_INTERNALS__.invoke('resolve_folder_path',{basePath:arguments[0],input:arguments[1]}).then(value=>done({ok:true,value}),error=>done({ok:false,error:String(error)}));",
        'args': [str(base), value],
    }, timeout=30)


def main(binary):
    with tempfile.TemporaryDirectory(prefix='WandererPath-', dir=Path.home()) as directory:
        fixture=Path(directory)
        literal=fixture / r'Client\Archive'
        literal.mkdir()
        driver=subprocess.Popen(['tauri-driver'], env=os.environ.copy(), start_new_session=True)
        session=None
        try:
            wait_for(lambda: web_request('GET','/status'),'tauri-driver readiness')
            result=web_request('POST','/session',{'capabilities':{'alwaysMatch':{'browserName':'wry','tauri:options':{'application':str(binary)}}}},timeout=90)
            session=result['sessionId']
            wait_for(lambda: text(session,'h1')==Path.home().name,'home in native window')
            home=Path.home().resolve()
            target=resolve(session, home, f'{fixture.name}/Client\\Archive')
            assert target['ok'], target
            value=target['value']
            assert value['path']==str(literal.resolve())
            assert [part['label'] for part in value['ancestors']]==['Home',fixture.name,r'Client\Archive']
            assert value['displayPath']==str(literal.resolve())
            assert resolve(session,home,'~')['value']['path']==str(home)
            assert not resolve(session,home,'../')['ok']
            literal.rmdir()
            assert not resolve(session,home,str(literal))['ok']
            assert text(session,'h1')==home.name
            print('PASS: native Tauri path command, literal Linux backslash, ancestors, home scope and removed pin survival',flush=True)
        finally:
            if session:
                try:web_request('DELETE',f'/session/{session}')
                except Exception:pass
            stop_driver(driver)

if __name__=='__main__':
    if len(sys.argv)!=2:raise SystemExit('Usage: verify_native_path_model.py /absolute/path/to/wanderer')
    main(Path(sys.argv[1]).resolve())

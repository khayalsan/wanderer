"""Synthetic 5,000-file selection and cancelled Move; no local filesystem access."""
import os
from pathlib import Path
from playwright.sync_api import sync_playwright

url = os.environ.get('WANDERER_DEMO_URL', 'http://127.0.0.1:1438/')
bridge = '''
const home='/synthetic/home', large=home+'/Large'; window.isTauri=true; window.moves=[];
const files=Array.from({length:5000},(_,i)=>({name:`File ${String(i).padStart(5,'0')}.txt`,
 path:`${large}/File ${String(i).padStart(5,'0')}.txt`,kind:'file',size:i+1,modified:1700000000+i,hidden:false}));
window.__TAURI_INTERNALS__={invoke:async(command,args={})=>{
 if(command==='list_places')return [{name:'Home',path:home}];
 if(command==='file_actions_available')return {renameMove:true,trash:false};
 if(command==='list_folder')return args.path===home
  ? {path:home,name:'Home',parent:null,entries:[{name:'Large',path:large,kind:'folder',size:null,modified:null,hidden:false}]}
  : {path:large,name:'Large',parent:home,entries:files};
 if(command==='move_file'){window.moves.push(args);throw 'Move must not run on Cancel';}
 throw `Unexpected command ${command}`;
}};
'''

with sync_playwright() as playwright:
    browser = playwright.chromium.launch(executable_path='/usr/bin/chromium' if Path('/usr/bin/chromium').exists() else None, headless=True, args=['--no-sandbox'])
    page = browser.new_page(viewport={'width':1120,'height':740})
    page.add_init_script(bridge)
    page.goto(url)
    page.get_by_role('option',name='Large, Folder').dblclick()
    page.get_by_role('heading',name='Large').wait_for()
    first=page.get_by_role('option',name='File 00000.txt, TXT file')
    last=page.get_by_role('option',name='File 04999.txt, TXT file')
    first.focus(); page.keyboard.press('Control+A')
    assert page.locator('.statusbar').inner_text().startswith('5000 selected')
    assert page.get_by_role('button',name='Move 5000 files…').count()==1
    page.keyboard.press('Home'); page.keyboard.press('Shift+End')
    assert last.get_attribute('aria-selected')=='true'
    assert page.locator('.statusbar').inner_text().startswith('5000 selected')
    page.get_by_role('button',name='Move 5000 files…').click()
    page.get_by_role('dialog',name='Move files').wait_for()
    assert '5000 files' in page.get_by_role('dialog',name='Move files').inner_text()
    page.get_by_role('button',name='Cancel',exact=True).click()
    assert page.get_by_role('dialog',name='Move files').count()==0
    assert page.evaluate('window.moves.length')==0
    assert page.locator('.statusbar').inner_text().startswith('5000 selected')
    print('PASS: 5000-file Ctrl+A, Shift+End, Move count and cancel without mutation')
    browser.close()

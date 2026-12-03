"""Exercise Path Bar and Pins with synthetic folders through the browser Tauri bridge."""
import os
from pathlib import Path
from playwright.sync_api import sync_playwright

bridge = r'''
const home='/synthetic/home';
const literal=home+'/Client\\Archive';
const projects=home+'/Projects';
const entry=(name,parent,kind='folder')=>({name,path:parent+'/'+name,kind,size:null,modified:null,hidden:false});
window.isTauri=true;
window.deferProject=false;
window.pendingProject=[];
window.syntheticFolders={
 [home]:{path:home,name:'Home',parent:null,entries:[entry('Client\\Archive',home),entry('Projects',home)]},
 [literal]:{path:literal,name:'Client\\Archive',parent:home,entries:[]},
 [projects]:{path:projects,name:'Projects',parent:home,entries:[entry('note.txt',projects,'file')]},
};
window.__TAURI_INTERNALS__={invoke:async(command,args={})=>{
 if(command==='list_places')return [{name:'Home',path:home}];
 if(command==='file_actions_available')return {renameMove:false,trash:false};
 if(command==='list_folder'){
  if(!window.syntheticFolders[args.path])throw 'Folder unavailable';
  if(window.deferProject&&args.path===projects)return new Promise(resolve=>window.pendingProject.push(()=>resolve(window.syntheticFolders[projects])));
  return window.syntheticFolders[args.path];
 }
 if(command==='resolve_folder_path'){
  const input=args.input;
  const path=input==='~'?home:input.startsWith('~/')?home+'/'+input.slice(2):input.startsWith('/')?input:args.basePath+'/'+input;
  if(path!==home&&!path.startsWith(home+'/'))throw 'Outside synthetic home';
  if(!window.syntheticFolders[path])throw 'Folder unavailable';
  const parts=path.slice(home.length).split('/').filter(Boolean);
  return {path,displayPath:path,ancestors:[{label:'Home',path:home},...parts.map((label,index)=>({label,path:home+'/'+parts.slice(0,index+1).join('/')}))]};
 }
 throw 'Unexpected command: '+command;
}};
'''

url=os.environ.get('WANDERER_DEMO_URL','http://127.0.0.1:1424/')
with sync_playwright() as playwright:
    browser=playwright.chromium.launch(executable_path='/usr/bin/chromium' if Path('/usr/bin/chromium').exists() else None,headless=True,args=['--no-sandbox'])
    page=browser.new_page(viewport={'width':1180,'height':760})
    page.add_init_script(bridge)
    page.goto(url)
    page.get_by_role('heading',name='Home').wait_for()
    page.get_by_role('button',name='Edit path (Ctrl+L or Command+L)').click()
    path=page.get_by_role('textbox',name='Folder path')
    page.screenshot(path='/tmp/wanderer-path-entry-light.png')
    path.fill(r'Client\Archive')
    path.press('Enter')
    page.get_by_role('heading',name=r'Client\Archive').wait_for()
    assert [part.inner_text() for part in page.locator('.crumb') .all()]==['Home',r'Client\Archive']
    page.get_by_role('button',name='Pin current folder').click()
    assert page.get_by_role('button',name=r'Client\Archive').count() >= 1
    page.screenshot(path='/tmp/wanderer-pins-light.png')
    page.get_by_role('button',name='Back (',exact=False).click()
    page.get_by_role('heading',name='Home').wait_for()
    page.get_by_role('button',name=r'Client\Archive',exact=False).first.click()
    page.get_by_role('heading',name=r'Client\Archive').wait_for()
    page.reload()
    page.get_by_role('heading',name='Home').wait_for()
    assert page.get_by_role('button',name=r'Client\Archive',exact=False).count() >= 1
    page.get_by_role('button',name='Edit path (Ctrl+L or Command+L)').focus()
    page.keyboard.press('Control+l')
    path.fill('Projects')
    path.press('Enter')
    page.get_by_role('heading',name='Projects').wait_for()
    page.get_by_role('textbox',name='Find in this folder').fill('note')
    page.get_by_role('option',name='note.txt, TXT file').click()
    page.keyboard.press('Control+l')
    path.fill('Gone')
    path.press('Enter')
    page.get_by_role('alert').filter(has_text='Folder unavailable').first.wait_for()
    assert page.get_by_role('heading',name='Projects').is_visible()
    assert page.evaluate('document.activeElement?.getAttribute("aria-label")')=='Folder path'
    page.keyboard.press('Escape')
    assert page.get_by_role('textbox',name='Folder path').count()==0
    assert page.get_by_role('textbox',name='Find in this folder').input_value()=='note'
    assert page.get_by_role('option',name='note.txt, TXT file').get_attribute('aria-selected')=='true'
    assert page.evaluate('document.activeElement?.getAttribute("aria-label")')=='note.txt, TXT file'
    page.get_by_role('button',name='Home',exact=True).first.click()
    page.get_by_role('heading',name='Home').wait_for()
    page.evaluate("delete window.syntheticFolders['/synthetic/home/Client\\\\Archive']")
    page.get_by_role('button',name=r'Client\Archive',exact=False).first.click()
    page.get_by_role('alert').filter(has_text='Folder unavailable').first.wait_for()
    assert page.get_by_role('heading',name='Home').is_visible()
    page.screenshot(path='/tmp/wanderer-path-pins-light.png')
    page.evaluate('window.deferProject=true')
    page.get_by_role('button',name='Edit path (Ctrl+L or Command+L)').click()
    path.fill('Projects')
    path.press('Enter')
    page.wait_for_function('window.pendingProject.length===1')
    page.keyboard.press('Escape')
    page.evaluate('window.pendingProject.shift()()')
    assert page.get_by_role('heading',name='Home').is_visible()
    page.get_by_role('button',name='Edit path (Ctrl+L or Command+L)').click()
    path.fill('Projects')
    path.press('Enter')
    page.wait_for_function('window.pendingProject.length===1')
    page.get_by_role('button',name='New tab (Ctrl+T or Command+T)').click()
    page.get_by_role('heading',name='Home').wait_for()
    page.evaluate('window.pendingProject.shift()()')
    assert page.get_by_role('heading',name='Home').is_visible()
    assert page.get_by_role('tab',name='Home').count()==2
    page.get_by_role('button',name='Settings',exact=False).click()
    page.locator('.theme-option input[value="dark"]').check()
    page.locator('.islands-setting input').check()
    page.get_by_role('button',name='Close settings').click()
    page.screenshot(path='/tmp/wanderer-path-pins-dark-islands.png')
    page.set_viewport_size({'width':660,'height':480})
    page.screenshot(path='/tmp/wanderer-path-pins-narrow.png')
    page.get_by_role('button',name='Edit path (Ctrl+L or Command+L)').click()
    page.screenshot(path='/tmp/wanderer-path-entry-narrow.png')
    assert page.evaluate('''() => { const input=document.querySelector('.path-entry input').getBoundingClientRect(); return input.width >= 80 && input.right <= innerWidth; }''')
    page.keyboard.press('Escape')
    print('PASS: synthetic Path Bar, native-style literal backslash ancestor, Pins persistence, failed path and missing pin survival, Escape focus, delayed reads, narrow entry')
    browser.close()

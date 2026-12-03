"""Synthetic bridge check for New Folder UI; no local files are touched."""
import os
from pathlib import Path
from playwright.sync_api import sync_playwright

bridge = r'''
const home='/synthetic/home';
const entry=(name,parent,kind='folder')=>({name,path:`${parent}/${name}`,kind,size:null,modified:null,hidden:false});
const folders={
 [home]:{path:home,name:'Home',parent:null,entries:[entry('Studio',home),entry('Archive',home)]},
 [`${home}/Studio`]:{path:`${home}/Studio`,name:'Studio',parent:home,entries:[entry('notes.txt',`${home}/Studio`,'file')]},
 [`${home}/Archive`]:{path:`${home}/Archive`,name:'Archive',parent:home,entries:[]},
};
window.isTauri=true;
window.__TAURI_INTERNALS__={invoke:async(command,args={})=>{
 if(command==='list_places')return [{name:'Home',path:home}];
 if(command==='file_actions_available')return {renameMove:true,trash:false};
 if(command==='list_folder'){
  if(!folders[args.path])throw 'Outside synthetic home';
  if(window.delayRefresh && args.path===`${home}/Studio`)return new Promise(resolve=>window.pendingRefresh.push(()=>resolve({...folders[args.path],entries:[...folders[args.path].entries]})));
  return {...folders[args.path],entries:[...folders[args.path].entries]};
 }
 if(command==='create_folder'){
  if(!folders[args.parentPath])throw 'Outside synthetic home';
  if(!args.name || args.name.includes('/'))throw 'Choose a single folder name';
  const path=`${args.parentPath}/${args.name}`;
  if(folders[path] || folders[args.parentPath].entries.some(item=>item.name===args.name))throw 'A file or folder with that name already exists';
  folders[path]={path,name:args.name,parent:args.parentPath,entries:[]};
  folders[args.parentPath].entries.push(entry(args.name,args.parentPath));
  return path;
 }
 throw `Unexpected ${command}`;
}};
window.pendingRefresh=[];window.delayRefresh=false;
'''

with sync_playwright() as playwright:
 browser=playwright.chromium.launch(executable_path='/usr/bin/chromium' if Path('/usr/bin/chromium').exists() else None,headless=True,args=['--no-sandbox'])
 page=browser.new_page(viewport={'width':1080,'height':720})
 page.add_init_script(bridge)
 page.goto(os.environ.get('WANDERER_DEMO_URL','http://127.0.0.1:1436/'))
 page.get_by_role('heading',name='Home').wait_for()
 page.get_by_role('option',name='Studio, Folder').dblclick()
 page.get_by_role('heading',name='Studio').wait_for()
 page.get_by_role('option',name='notes.txt, TXT file').click()
 page.get_by_role('button',name='New folder',exact=True).focus()
 page.keyboard.press('Control+Shift+n')
 dialog=page.get_by_role('dialog',name='New folder')
 assert dialog.is_visible()
 assert page.evaluate('document.activeElement?.getAttribute("class")')=='action-input'
 tab_count=page.get_by_role('tab').count()
 page.keyboard.press('Control+t')
 assert page.get_by_role('tab').count()==tab_count
 page.keyboard.press('Escape')
 assert not dialog.is_visible()
 page.wait_for_function('document.activeElement?.classList.contains("new-folder-button")')
 assert page.get_by_role('option',name='notes.txt, TXT file').get_attribute('aria-selected')=='true'
 page.get_by_role('button',name='New folder',exact=True).click()
 dialog.get_by_role('textbox',name='Folder name').fill('notes.txt')
 dialog.get_by_role('button',name='Create folder').click()
 assert 'already exists' in dialog.get_by_role('alert').inner_text()
 dialog.get_by_role('textbox',name='Folder name').fill('Client élan')
 page.screenshot(path='/tmp/wanderer-new-folder-dialog.png')
 page.evaluate('window.delayRefresh=true')
 dialog.get_by_role('button',name='Create folder').click()
 page.wait_for_function('window.pendingRefresh.length===1')
 page.get_by_role('button',name='New tab (Ctrl+T or Command+T)').click()
 page.get_by_role('heading',name='Home').wait_for()
 page.get_by_role('option',name='Archive, Folder').dblclick()
 page.get_by_role('heading',name='Archive').wait_for()
 page.get_by_role('tab',name='Archive').focus()
 page.evaluate('window.pendingRefresh.shift()()')
 assert page.get_by_role('heading',name='Archive').is_visible()
 assert page.evaluate('document.activeElement?.getAttribute("role")')=='tab'
 assert page.get_by_role('option',name='Client élan, Folder').count()==0
 print('PASS: synthetic New Folder collision, modal focus, shortcut isolation, and late refresh tab isolation')
 browser.close()

"""Exercise Copy and Duplicate through a synthetic Tauri bridge."""
import os
from pathlib import Path
from playwright.sync_api import sync_playwright

bridge=r'''
const home='/synthetic/home', studio=`${home}/Studio`;
const entry=(name,parent,kind='file')=>({name,path:`${parent}/${name}`,kind,size:4,modified:null,hidden:false});
const folders={
 [home]:{path:home,name:'Home',parent:null,entries:[entry('Studio',home,'folder'),entry('Archive',home,'folder')]},
 [studio]:{path:studio,name:'Studio',parent:home,entries:[entry('memo.txt',studio)]},
 [`${home}/Archive`]:{path:`${home}/Archive`,name:'Archive',parent:home,entries:[]},
};
window.isTauri=true;window.delayRefresh=false;window.pendingRefresh=[];
window.__TAURI_INTERNALS__={invoke:async(command,args={})=>{
 if(command==='list_places')return [{name:'Home',path:home}];
 if(command==='file_actions_available')return {renameMove:true,trash:false,copy:true};
 if(command==='list_folder'){
  if(!folders[args.path])throw 'outside synthetic home';
  if(window.delayRefresh && args.path===studio)return new Promise(resolve=>window.pendingRefresh.push(()=>resolve({...folders[studio],entries:[...folders[studio].entries]})));
  return {...folders[args.path],entries:[...folders[args.path].entries]};
 }
 if(command==='copy_file' || command==='duplicate_file'){
  const target=command==='duplicate_file'?studio:args.targetFolder;
  const name=command==='duplicate_file'?'memo copy.txt':args.newName;
  if(folders[target].entries.some(item=>item.name===name))throw 'A file or folder with that name already exists';
  folders[target].entries.push(entry(name,target));return `${target}/${name}`;
 }
 throw `unexpected ${command}`;
}};
'''
with sync_playwright() as playwright:
 browser=playwright.chromium.launch(executable_path='/usr/bin/chromium' if Path('/usr/bin/chromium').exists() else None,headless=True,args=['--no-sandbox'])
 page=browser.new_page(viewport={'width':1080,'height':720})
 page.add_init_script(bridge)
 page.goto(os.environ.get('WANDERER_DEMO_URL','http://127.0.0.1:1437/'))
 page.get_by_role('heading',name='Home').wait_for()
 page.get_by_role('option',name='Studio, Folder').dblclick()
 page.get_by_role('option',name='memo.txt, TXT file').click()
 page.get_by_role('button',name='Copy…').click()
 dialog=page.get_by_role('dialog',name='Copy file')
 assert dialog.is_visible()
 page.wait_for_timeout(250)
 page.screenshot(path='/tmp/wanderer-copy-dialog-synthetic.png')
 page.keyboard.press('Control+t')
 assert page.get_by_role('tab').count()==1
 dialog.get_by_role('button',name='Copy here').click()
 assert 'already exists' in dialog.get_by_role('alert').inner_text()
 page.keyboard.press('Escape')
 assert not dialog.is_visible()
 page.get_by_role('button',name='Duplicate').click()
 page.evaluate('window.delayRefresh=true')
 page.get_by_role('dialog',name='Duplicate file').get_by_role('button',name='Duplicate').click()
 page.wait_for_function('window.pendingRefresh.length===1')
 page.get_by_role('button',name='New tab (Ctrl+T or Command+T)').click()
 page.get_by_role('heading',name='Home').wait_for()
 page.get_by_role('option',name='Archive, Folder').dblclick()
 page.get_by_role('heading',name='Archive').wait_for()
 page.get_by_role('tab',name='Archive').focus()
 page.evaluate('window.pendingRefresh.shift()()')
 assert page.get_by_role('heading',name='Archive').is_visible()
 assert page.evaluate('document.activeElement?.getAttribute("role")')=='tab'
 print('PASS: synthetic Copy collision, modal shortcut isolation, Duplicate and late refresh tab isolation')
 browser.close()

"""Synthetic same-folder action refresh race; bridge only, no native IO."""
import os
from pathlib import Path
from playwright.sync_api import sync_playwright
bridge=r'''
const home='/synthetic/home';
const entry=name=>({name,path:`${home}/${name}`,kind:'file',size:8,modified:null,hidden:false});
const files=[entry('Alpha.txt'),entry('Beta.txt')];
window.isTauri=true; window.deferRefresh=false; window.pendingRefresh=[]; window.pendingOpen=[];
window.__TAURI_INTERNALS__={invoke:async(command,args={})=>{
 if(command==='list_places') return [{name:'Home',path:home}];
 if(command==='file_actions_available') return {renameMove:true,trash:false};
 if(command==='list_folder') {
  if(window.deferRefresh) return new Promise((resolve,reject)=>window.pendingRefresh.push({resolve:()=>resolve({path:home,name:'Home',parent:null,entries:[...files]}),reject:()=>reject('Refresh unavailable')}));
  return {path:home,name:'Home',parent:null,entries:[...files]};
 }
 if(command==='open_file') return new Promise((resolve,reject)=>window.pendingOpen.push({resolve,reject}));
 if(command==='rename_file') {const item=files.find(item=>item.path===args.path); if(!item) throw 'missing'; item.name=args.newName;item.path=`${home}/${args.newName}`;return item.path;}
 throw `unexpected ${command}`;
}};
'''
with sync_playwright() as playwright:
 browser=playwright.chromium.launch(executable_path='/usr/bin/chromium' if Path('/usr/bin/chromium').exists() else None,headless=True,args=['--no-sandbox'])
 for outcome in ("success","reject","closed"):
  page=browser.new_page()
  page.add_init_script(bridge)
  page.goto(os.environ.get('WANDERER_DEMO_URL','http://127.0.0.1:1425/'))
  page.get_by_role('heading',name='Home').wait_for()
  page.get_by_role('button',name='New tab (Ctrl+T or Command+T)').click()
  page.get_by_role('option',name='Beta.txt, TXT file').click()
  page.get_by_role('tab').first.click()
  page.get_by_role('option',name='Alpha.txt, TXT file').click()
  page.get_by_role('button',name='Rename',exact=True).click()
  dialog=page.get_by_role('dialog',name='Rename file')
  dialog.get_by_role('textbox',name='File name').fill('Renamed.txt')
  page.evaluate('window.deferRefresh=true')
  dialog.get_by_role('button',name='Rename',exact=True).click()
  page.wait_for_function('window.pendingRefresh.length===1')
  page.get_by_role('tab').nth(1).click()
  assert page.get_by_role('option',name='Beta.txt, TXT file').get_attribute('aria-selected')=='true'
  if outcome == 'closed': page.get_by_role('button',name='Close Home tab').first.click()
  page.evaluate('window.pendingRefresh[0].reject()' if outcome == 'reject' else 'window.pendingRefresh[0].resolve()')
  assert page.get_by_role('option',name='Beta.txt, TXT file').get_attribute('aria-selected')=='true'
  assert page.locator('.state-view h2').count()==0
  assert page.get_by_role('tab').last.get_attribute('aria-selected')=='true'
  if outcome == 'closed':
   assert page.get_by_role('tab').count()==1
  else:
   page.evaluate('window.deferRefresh=false')
   page.get_by_role('tab').first.click()
   if outcome == 'reject': assert 'refresh' in page.locator('.state-view').inner_text().lower()
   else: assert page.get_by_role('option',name='Renamed.txt, TXT file').get_attribute('aria-selected')=='true'
  page.close()
 page=browser.new_page()
 page.add_init_script(bridge)
 page.goto(os.environ.get('WANDERER_DEMO_URL','http://127.0.0.1:1425/'))
 page.get_by_role('heading',name='Home').wait_for()
 page.get_by_role('option',name='Alpha.txt, TXT file').click()
 page.get_by_role('button',name='Open with default app').click()
 page.wait_for_function('window.pendingOpen.length===1')
 page.get_by_role('button',name='New tab (Ctrl+T or Command+T)').click()
 page.get_by_role('option',name='Beta.txt, TXT file').click()
 page.evaluate('window.pendingOpen[0].reject("Opener unavailable")')
 assert page.locator('.file-action-error').count()==0
 page.get_by_role('tab').first.click()
 assert 'Opener unavailable' in page.locator('.file-action-error').inner_text()
 page.close()
 print('PASS: same-folder A/B post-action success, rejection, closed origin and OS-open error remain scoped')
 browser.close()

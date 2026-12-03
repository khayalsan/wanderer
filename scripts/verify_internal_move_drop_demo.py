"""Exercise pointer-only internal Move with a synthetic Tauri bridge."""
import os
from pathlib import Path
from playwright.sync_api import sync_playwright

BRIDGE = r'''
const home='/synthetic/home', studio=home+'/Studio', archive=studio+'/Archive';
const file=(name)=>({name,path:studio+'/'+name,kind:'file',size:12,modified:null,hidden:false});
const folder=(name,path)=>({name,path,kind:'folder',size:null,modified:null,hidden:false});
window.isTauri=true; window.moves=[]; window.contents=['alpha.txt','beta.txt'];
window.__TAURI_INTERNALS__={invoke:async(command,args={})=>{
 if(command==='list_places')return [{name:'Home',path:home}];
 if(command==='file_actions_available')return {renameMove:true,trash:false};
 if(command==='list_folder'){
  if(args.path===home)return {path:home,name:'Home',parent:null,entries:[folder('Studio',studio)]};
  if(args.path===studio)return {path:studio,name:'Studio',parent:home,entries:[folder('Archive',archive),...window.contents.map(file)]};
  if(args.path===archive)return {path:archive,name:'Archive',parent:studio,entries:[]};
  throw 'Outside Home';
 }
 if(command==='move_file'){
  window.moves.push({path:args.path,targetFolder:args.targetFolder});
  if(args.targetFolder!==archive)throw 'Wrong destination';
  if(args.path.endsWith('beta.txt'))throw 'A file named beta.txt already exists in Archive';
  window.contents=window.contents.filter(name=>name!=='alpha.txt');
  return archive+'/alpha.txt';
 }
 throw 'Unexpected '+command;
}};
'''

def drag(page, source, target, release=True):
    a=source.bounding_box(); b=target.bounding_box()
    page.mouse.move(a['x']+a['width']/2,a['y']+a['height']/2)
    page.mouse.down()
    page.mouse.move(b['x']+b['width']/2,b['y']+b['height']/2,steps=8)
    if release: page.mouse.up()

with sync_playwright() as playwright:
    browser=playwright.chromium.launch(executable_path='/usr/bin/chromium' if Path('/usr/bin/chromium').exists() else None,headless=True,args=['--no-sandbox'])
    page=browser.new_page(viewport={'width':1100,'height':720})
    page.add_init_script(BRIDGE)
    page.goto(os.environ.get('WANDERER_DEMO_URL','http://127.0.0.1:1442/'))
    page.get_by_role('heading',name='Home').wait_for()
    page.get_by_role('option',name='Studio, Folder').dblclick()
    page.get_by_role('heading',name='Studio').wait_for()
    alpha=page.get_by_role('option',name='alpha.txt, TXT file')
    beta=page.get_by_role('option',name='beta.txt, TXT file')
    archive=page.get_by_role('option',name='Archive, Folder')
    alpha.click(); archive.click(modifiers=['Control'])
    drag(page,alpha,archive)
    assert page.get_by_role('dialog').count()==0 and page.evaluate('window.moves.length')==0
    alpha.click(); beta.click(modifiers=['Control'])
    assert page.locator('.file-item.selected').count()==2
    drag(page,alpha,beta)
    assert page.get_by_role('dialog').count()==0 and page.evaluate('window.moves.length')==0
    drag(page,alpha,archive,release=False)
    assert archive.get_attribute('class').find('drop-target')>=0
    page.screenshot(path='/tmp/wanderer-internal-drag-synthetic.png',animations='disabled')
    page.keyboard.press('Escape'); page.mouse.up()
    assert page.get_by_role('dialog').count()==0 and page.evaluate('window.moves.length')==0
    drag(page,alpha,archive)
    dialog=page.get_by_role('dialog',name='Move files'); dialog.wait_for()
    assert page.evaluate('window.moves.length')==0
    assert 'Archive' in dialog.locator('.destination-path').inner_text()
    page.screenshot(path='/tmp/wanderer-internal-drop-synthetic.png',animations='disabled')
    page.keyboard.press('Escape')
    assert dialog.count()==0 and page.evaluate('window.moves.length')==0
    assert page.locator('.file-item.selected').count()==2
    page.wait_for_function('document.activeElement?.getAttribute("aria-label")==="alpha.txt, TXT file"')
    drag(page,alpha,archive)
    dialog=page.get_by_role('dialog',name='Move files'); dialog.wait_for()
    dialog.get_by_role('button',name='Move here').click()
    page.get_by_text('1 of 2 completed. Failed items remain selected.').wait_for()
    assert 'already exists' in page.locator('.action-results').inner_text()
    assert page.evaluate('window.moves.length')==2
    page.get_by_role('button',name='Done').click()
    page.get_by_role('option',name='beta.txt, TXT file').wait_for()
    assert page.get_by_role('option',name='alpha.txt, TXT file').count()==0
    assert page.get_by_role('option',name='beta.txt, TXT file').get_attribute('aria-selected')=='true'
    page.get_by_role('button',name='Grid view (⌘2)').click()
    beta=page.get_by_role('option',name='beta.txt, TXT file'); archive=page.get_by_role('option',name='Archive, Folder')
    drag(page,beta,archive)
    page.get_by_role('dialog',name='Move file').wait_for()
    page.keyboard.press('Escape')
    assert page.evaluate('window.moves.length')==2
    page.get_by_role('button',name='List view (⌘1)').click()
    page.get_by_role('button',name='Settings (Ctrl+,)').click()
    page.locator('input[name="appearance-theme"][value="dark"]').check()
    page.get_by_role('switch',name='Islands').check()
    page.keyboard.press('Escape')
    page.set_viewport_size({'width':660,'height':480})
    beta=page.get_by_role('option',name='beta.txt, TXT file'); archive=page.get_by_role('option',name='Archive, Folder')
    drag(page,beta,archive,release=False)
    assert archive.get_attribute('class').find('drop-target')>=0
    page.screenshot(path='/tmp/wanderer-internal-drag-dark-narrow.png',animations='disabled')
    page.keyboard.press('Escape'); page.mouse.up()
    assert page.get_by_role('dialog').count()==0 and page.evaluate('window.moves.length')==2
    page.set_viewport_size({'width':1100,'height':720})
    page.keyboard.press('Control+t')
    page.get_by_role('heading',name='Home').wait_for()
    page.get_by_role('tab',name='Studio').click()
    beta=page.get_by_role('option',name='beta.txt, TXT file'); archive=page.get_by_role('option',name='Archive, Folder')
    drag(page,beta,archive,release=False)
    page.keyboard.press('Control+Tab')
    page.mouse.up()
    assert page.get_by_role('heading',name='Home').is_visible()
    assert page.get_by_role('dialog').count()==0
    assert page.evaluate('window.moves.length')==2
    print('PASS: internal drop confirmation, collision/partial results, selection, Escape and tab isolation')
    browser.close()

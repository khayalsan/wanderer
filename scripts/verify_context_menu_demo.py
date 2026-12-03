"""Small synthetic check for the in-app menu; no native files are touched."""
import os
from pathlib import Path
from playwright.sync_api import sync_playwright

BRIDGE = r'''
const home='/synthetic/home', studio=home+'/Studio';
const folder=(name,path)=>({name,path,kind:'folder',size:null,modified:null,hidden:false});
const file=name=>({name,path:studio+'/'+name,kind:'file',size:12,modified:null,hidden:false});
window.isTauri=true;
window.__TAURI_INTERNALS__={invoke:async(command,args={})=>{
 if(command==='list_places')return [{name:'Home',path:home}];
 if(command==='file_actions_available')return {renameMove:true,trash:false};
 if(command==='list_folder')return args.path===home?{path:home,name:'Home',parent:null,entries:[folder('Studio',studio)]}:args.path===studio?{path:studio,name:'Studio',parent:home,entries:[folder('Archive',studio+'/Archive'),file('alpha.txt'),file('beta.txt')]}:{path:studio+'/Archive',name:'Archive',parent:studio,entries:[]};
 if(command==='preview_file')return {status:'text',text:'synthetic',size:9};
 throw 'Unexpected '+command;
}};
'''

with sync_playwright() as p:
    browser=p.chromium.launch(executable_path='/usr/bin/chromium' if Path('/usr/bin/chromium').exists() else None,headless=True,args=['--no-sandbox'])
    page=browser.new_page(viewport={'width':650,'height':500})
    page.add_init_script(BRIDGE)
    page.goto(os.environ.get('WANDERER_DEMO_URL','http://127.0.0.1:1462/'))
    page.get_by_role('option',name='Studio, Folder').dblclick()
    alpha=page.get_by_role('option',name='alpha.txt, TXT file')
    beta=page.get_by_role('option',name='beta.txt, TXT file')
    alpha.click(); beta.click(modifiers=['Control'])
    alpha.click(button='right')
    menu=page.get_by_role('menu')
    assert '2 selected' in menu.inner_text() and alpha.get_attribute('aria-selected')=='true' and beta.get_attribute('aria-selected')=='true'
    assert menu.get_by_role('menuitem',name='Move 2 files…').count()==1
    bounds=menu.bounding_box(); assert bounds['x']>=0 and bounds['x']+bounds['width']<=650 and bounds['y']+bounds['height']<=500
    page.screenshot(path='/tmp/wanderer-context-menu-narrow.png',animations='disabled')
    page.keyboard.press('Escape')
    assert menu.count()==0 and alpha.evaluate('(node)=>document.activeElement===node')
    beta.click(button='right')
    menu.get_by_role('menuitem',name='Move 2 files…').press('Enter')
    page.get_by_role('dialog',name='Move files').wait_for()
    page.keyboard.press('Escape')
    page.get_by_role('button',name='Grid view',exact=False).click()
    page.get_by_role('option',name='Archive, Folder').click(button='right')
    menu.get_by_role('menuitem',name='Open folder').wait_for()
    assert alpha.get_attribute('aria-selected')!='true'
    menu.get_by_role('menuitem',name='Open folder').press('Enter')
    page.get_by_role('heading',name='Archive').wait_for()
    page.wait_for_function('document.activeElement?.classList.contains("file-canvas")')
    page.get_by_role('button',name='Back',exact=False).click()
    page.get_by_role('heading',name='Studio').wait_for()
    alpha=page.get_by_role('option',name='alpha.txt, TXT file'); alpha.click()
    page.keyboard.press('Shift+F10')
    menu.get_by_role('menuitem',name='Quick Preview').wait_for()
    page.keyboard.press('Escape')
    page.locator('.file-canvas').focus(); page.keyboard.press('ContextMenu')
    menu.get_by_role('menuitem',name='Quick Preview').press('Enter')
    page.locator('.quick-preview-dialog').wait_for()
    page.keyboard.press('Escape')
    page.keyboard.press('Shift+F10')
    page.keyboard.press('Control+t')
    page.get_by_role('heading',name='Home').wait_for()
    assert menu.count()==0
    large=browser.new_page(viewport={'width':900,'height':620})
    large.add_init_script(BRIDGE.replace("file('beta.txt')]", "file('beta.txt'),...Array.from({length:5000},(_,i)=>file(`Item ${String(i).padStart(5,'0')}.txt`))]"))
    large.goto(os.environ.get('WANDERER_DEMO_URL','http://127.0.0.1:1462/'))
    large.get_by_role('option',name='Studio, Folder').dblclick()
    large.get_by_role('option',name='alpha.txt, TXT file').focus()
    large.keyboard.press('End')
    large.wait_for_function('document.activeElement?.dataset.path?.endsWith("Item 04999.txt")')
    large.locator('.file-canvas').evaluate('(node)=>node.scrollTop=0')
    large.wait_for_function('!document.querySelector(".file-item[data-path$=\'Item 04999.txt\']")')
    large.locator('.file-canvas').focus()
    large.keyboard.press('ContextMenu')
    assert 'Item 04999.txt' in large.get_by_role('menu').inner_text()
    large.keyboard.press('Escape')
    assert large.get_by_role('menu').count()==0 and large.locator('.file-canvas').evaluate('(node)=>document.activeElement===node')
    large.keyboard.press('Control+a')
    large.get_by_role('option',name='alpha.txt, TXT file').click(button='right')
    assert '5003 selected' in large.get_by_role('menu').inner_text()
    assert large.get_by_role('menuitem',name='Close menu').evaluate('(node)=>document.activeElement===node')
    large.keyboard.press('Tab')
    assert large.get_by_role('menu').count()==0
    assert large.get_by_role('option',name='alpha.txt, TXT file').evaluate('(node)=>document.activeElement===node')
    print('PASS: selection, right-click, keyboard menu, clamping, Move/Preview dialogs, folder focus, tab switch and offscreen fallback')
    browser.close()

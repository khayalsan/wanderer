"""Out-of-order tab navigation through a synthetic Tauri bridge; no native IO."""
import os
from pathlib import Path
from playwright.sync_api import sync_playwright

bridge = r'''
const home = '/synthetic/home';
const entry = (name, parent, kind='folder') => ({name, path:`${parent}/${name}`, kind, size:null, modified:null, hidden:false});
const folders = {
 [home]: {path:home,name:'Home',parent:null,entries:[entry('Projects',home),entry('Archive',home)]},
 [`${home}/Projects`]: {path:`${home}/Projects`,name:'Projects',parent:home,entries:[entry('note.txt',`${home}/Projects`,'file')]},
 [`${home}/Archive`]: {path:`${home}/Archive`,name:'Archive',parent:home,entries:[]},
};
window.isTauri = true;
window.pendingReads = [];
window.deferReads = false;
window.__TAURI_INTERNALS__ = {invoke: async (command,args={}) => {
 if(command==='list_places') return [{name:'Home',path:home}];
 if(command==='file_actions_available') return {renameMove:true,trash:false};
 if(command==='list_folder') {
  if (!folders[args.path]) throw 'outside synthetic home';
  if (window.deferReads && args.path !== home) return new Promise(resolve => window.pendingReads.push({path:args.path,resolve:()=>resolve(folders[args.path])}));
  return folders[args.path];
 }
 throw `unexpected ${command}`;
}};
'''
url=os.environ.get('WANDERER_DEMO_URL','http://127.0.0.1:1424/')
with sync_playwright() as playwright:
 browser=playwright.chromium.launch(executable_path='/usr/bin/chromium' if Path('/usr/bin/chromium').exists() else None,headless=True,args=['--no-sandbox'])
 page=browser.new_page(viewport={'width':1100,'height':720})
 page.add_init_script(bridge)
 page.goto(url)
 page.get_by_role('heading',name='Home').wait_for()
 page.evaluate("() => { const badge=document.createElement('div'); badge.textContent='SYNTHETIC BROWSER FIXTURE'; badge.style.cssText='position:fixed;z-index:40;top:104px;right:12px;padding:6px 9px;border-radius:6px;background:#162c45;color:white;font:700 10px system-ui;letter-spacing:.07em';document.body.append(badge); }")
 page.evaluate('window.deferReads = true')
 page.get_by_role('option',name='Projects, Folder').dblclick()
 page.wait_for_function('window.pendingReads.length === 1')
 page.get_by_role('button',name='New tab (Ctrl+T or Command+T)').click()
 page.get_by_role('option',name='Archive, Folder').dblclick()
 page.wait_for_function('window.pendingReads.length === 2')
 page.evaluate('window.pendingReads[1].resolve()')
 page.get_by_role('heading',name='Archive').wait_for()
 active=page.get_by_role('tab',name='Archive')
 active.focus()
 page.evaluate('window.pendingReads[0].resolve()')
 assert page.get_by_role('heading',name='Archive').is_visible()
 assert active.get_attribute('aria-selected')=='true'
 assert page.evaluate('document.activeElement?.getAttribute("role")')=='tab'
 page.get_by_role('tab',name='Projects').click()
 assert page.get_by_role('heading',name='Projects').is_visible()
 page.get_by_role('textbox',name='Find in this folder').fill('note')
 page.get_by_role('option',name='note.txt, TXT file').click()
 page.get_by_role('tab',name='Archive').click()
 page.get_by_role('tab',name='Projects').click()
 assert page.get_by_role('textbox',name='Find in this folder').input_value() == 'note'
 assert page.get_by_role('option',name='note.txt, TXT file').get_attribute('aria-selected') == 'true'
 page.get_by_role('button',name='Back (Ctrl+[)').click()
 page.get_by_role('heading',name='Home').wait_for()
 page.get_by_role('tab',name='Archive').click()
 assert page.get_by_role('heading',name='Archive').is_visible()
 page.get_by_role('button',name='New tab (Ctrl+T or Command+T)').click()
 page.get_by_role('option',name='Projects, Folder').dblclick()
 page.wait_for_function('window.pendingReads.filter(x => x.path.endsWith("Projects")).length >= 3')
 page.get_by_role('button',name='Close Home tab').last.click()
 page.evaluate('window.pendingReads.filter(x => x.path.endsWith("Projects")).at(-1).resolve()')
 assert page.get_by_role('heading',name='Archive').is_visible()
 assert page.get_by_role('tab',name='Projects').count()==0
 page.evaluate('window.pendingReads.filter(x => x.path.endsWith("Archive")).at(-1)?.resolve()')
 page.get_by_role('tab',name='Archive').focus()
 page.keyboard.press('ArrowLeft')
 assert page.get_by_role('tab',name='Home').get_attribute('aria-selected') == 'true'
 page.keyboard.press('ArrowRight')
 assert page.get_by_role('tab',name='Archive').get_attribute('aria-selected') == 'true'
 page.screenshot(path='/tmp/wanderer-tabs-synthetic.png')
 page.get_by_role('button',name='Settings',exact=False).click()
 before=page.get_by_role('tab').count()
 page.keyboard.press('Control+t')
 assert page.get_by_role('tab').count() == before, 'tab shortcut acted behind Settings'
 page.locator('.theme-option input[value="dark"]').check()
 page.locator('.islands-setting input').check()
 page.get_by_role('button',name='Close settings').click()
 page.screenshot(path='/tmp/wanderer-tabs-dark-islands.png')
 page.set_viewport_size({'width':660,'height':480})
 page.screenshot(path='/tmp/wanderer-tabs-narrow.png')
 print('PASS: synthetic out-of-order tabs, focus, independent Back, closed pending read')
 browser.close()

"""Synthetic bridge checks for bounded inert previews and focus isolation."""
import os
from pathlib import Path
from playwright.sync_api import sync_playwright

bridge=r'''
const home='/synthetic/home', studio=`${home}/Studio`;
const entry=(name)=>({name,path:`${studio}/${name}`,kind:'file',size:70000,modified:null,hidden:false});
const excerpt=('# Weekly notes\n\n- Review the project files\n- Prepare a clean handoff\n\n').repeat(1200).slice(0,65536);
window.isTauri=true;window.pending=[];window.defer=false;
window.__TAURI_INTERNALS__={invoke:async(command,args={})=>{
 if(command==='list_places')return [{name:'Home',path:home}];
 if(command==='file_actions_available')return {renameMove:false,trash:false};
 if(command==='list_folder')return args.path===home
  ? {path:home,name:'Home',parent:null,entries:[{name:'Studio',path:studio,kind:'folder',size:null,modified:null,hidden:false}]}
  : {path:studio,name:'Studio',parent:home,entries:[entry('large.md'),entry('markup.html'),entry('bad.txt')]};
 if(command==='preview_file'){
  const result=args.path.endsWith('large.md')?{status:'truncated',text:excerpt}:
   args.path.endsWith('markup.html')?{status:'text',text:'<script>alert("inert")</script>'}:{status:'unsupported',text:null};
  if(window.defer)return new Promise(resolve=>window.pending.push(()=>resolve(result)));
  return result;
 }
 throw `unexpected ${command}`;
}};
'''
with sync_playwright() as playwright:
 browser=playwright.chromium.launch(executable_path='/usr/bin/chromium' if Path('/usr/bin/chromium').exists() else None,headless=True,args=['--no-sandbox'])
 page=browser.new_page(viewport={'width':1100,'height':720})
 page.add_init_script(bridge)
 page.goto(os.environ.get('WANDERER_DEMO_URL','http://127.0.0.1:1441/'))
 page.get_by_role('heading',name='Home').wait_for()
 page.get_by_role('option',name='Studio, Folder').dblclick()
 page.get_by_role('option',name='large.md, MD file').click()
 page.keyboard.press('Space')
 dialog=page.get_by_role('dialog',name='large.md')
 dialog.get_by_text('Showing the first 64 KB. The rest stays unopened.').wait_for()
 assert len(dialog.locator('pre').inner_text())==65536
 assert page.get_by_role('tab').count()==1
 page.keyboard.press('Control+t')
 assert page.get_by_role('tab').count()==1
 page.screenshot(path='/tmp/wanderer-bounded-preview-synthetic.png',animations='disabled')
 page.keyboard.press('Escape')
 assert dialog.count()==0
 page.wait_for_function('document.activeElement?.getAttribute("aria-label")==="large.md, MD file"')
 page.get_by_role('option',name='markup.html, HTML file').click()
 page.keyboard.press('Space')
 dialog=page.get_by_role('dialog',name='markup.html')
 assert '<script>alert("inert")</script>' in dialog.locator('pre').inner_text()
 assert dialog.locator('script').count()==0
 page.keyboard.press('Escape')
 page.get_by_role('option',name='bad.txt, TXT file').click()
 page.keyboard.press('Space')
 assert page.get_by_text('No text preview available').is_visible()
 page.keyboard.press('Escape')
 page.wait_for_function('document.activeElement?.getAttribute("aria-label")==="bad.txt, TXT file"')
 page.evaluate('window.defer=true')
 page.keyboard.press('Space')
 page.wait_for_function('window.pending.length===1')
 page.keyboard.press('Escape')
 page.get_by_role('button',name='New tab (Ctrl+T or Command+T)').click()
 page.get_by_role('heading',name='Home').wait_for()
 page.evaluate('window.pending.shift()()')
 assert page.get_by_role('dialog').count()==0
 assert page.get_by_role('heading',name='Home').is_visible()
 print('PASS: synthetic truncated/markup preview, Escape focus, modal isolation and stale response dismissal')
 browser.close()

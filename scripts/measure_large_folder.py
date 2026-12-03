"""Repeatable synthetic Tauri-bridge renderer measurements (no native IO)."""
import json
import os
import statistics
from pathlib import Path
from playwright.sync_api import sync_playwright

COUNT=int(os.environ.get('WANDERER_PERF_COUNT','5000'))
URL=os.environ.get('WANDERER_PERF_URL','http://127.0.0.1:1438/')
bridge=f'''
const home='/synthetic/home', folder=`${{home}}/Large`;
const entries=Array.from({{length:{COUNT}}},(_,i)=>({{
 name:`File ${{String(i).padStart(5,'0')}}.txt`,path:`${{folder}}/File ${{String(i).padStart(5,'0')}}.txt`,
 kind:'file',size:i+1,modified:1700000000+i,hidden:false
}}));
window.isTauri=true;
window.__TAURI_INTERNALS__={{invoke:async(command,args={{}})=>{{
 if(command==='list_places')return [{{name:'Home',path:home}}];
 if(command==='file_actions_available')return {{renameMove:false,trash:false}};
 if(command==='list_folder')return args.path===home
  ? {{path:home,name:'Home',parent:null,entries:[{{name:'Large',path:folder,kind:'folder',size:null,modified:null,hidden:false}}]}}
  : {{path:folder,name:'Large',parent:home,entries}};
 throw `unexpected ${{command}}`;
}}}};
'''

with sync_playwright() as playwright:
 browser=playwright.chromium.launch(executable_path='/usr/bin/chromium' if Path('/usr/bin/chromium').exists() else None,headless=True,args=['--no-sandbox'])
 page=browser.new_page(viewport={'width':1120,'height':740})
 page.add_init_script(bridge)
 page.goto(URL)
 page.get_by_role('heading',name='Home').wait_for()
 def measure(view):
  if view=='grid':page.get_by_role('button',name='Grid view',exact=False).click()
  else:page.get_by_role('button',name='List view',exact=False).click()
  page.evaluate('window.perfStart=performance.now()')
  page.get_by_role('option',name='Large, Folder').dblclick()
  page.get_by_role('heading',name='Large').wait_for()
  page.wait_for_function('document.querySelectorAll(".file-item").length > 0')
  initial=page.evaluate('performance.now()-window.perfStart')
  costs=page.evaluate('''async()=>{
   const canvas=document.querySelector('.file-canvas');
   const sample=[];
   for(let i=0;i<12;i++){
    const start=performance.now();canvas.scrollTop=(i%2)*canvas.scrollHeight;
    await new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)));
    sample.push(performance.now()-start);
   }
   const first=document.querySelector('.file-item');first.focus();
   const keys=[];
   for(let i=0;i<12;i++){
    const start=performance.now();first.dispatchEvent(new KeyboardEvent('keydown',{key:'ArrowDown',bubbles:true}));
    await new Promise(resolve=>requestAnimationFrame(resolve));keys.push(performance.now()-start);
   }
   return {scroll:sample,keyboard:keys,domItems:document.querySelectorAll('.file-item').length,
    selected:document.querySelectorAll('.file-item[aria-selected="true"]').length,
    focused:document.activeElement?.classList.contains('file-item')};
  }''')
  assert 0<costs['domItems']<=COUNT and costs['selected']==1 and costs['focused']
  page.get_by_role('button',name='Back',exact=False).click()
  page.get_by_role('heading',name='Home').wait_for()
  return {'initial_ms':round(initial,1),'scroll_median_ms':round(statistics.median(costs['scroll']),1),'keyboard_median_ms':round(statistics.median(costs['keyboard']),1),'dom_items':costs['domItems']}
 results={'count':COUNT,'list':measure('list'),'grid':measure('grid')}
 page.get_by_role('option',name='Large, Folder').dblclick()
 page.get_by_role('heading',name='Large').wait_for()
 page.locator('.file-item').first.focus()
 page.keyboard.press('End')
 last=page.locator(f'.file-item[data-file-index="{COUNT-1}"]')
 page.wait_for_function('(index)=>document.querySelector(`[data-file-index="${index}"]`)?.getAttribute("aria-selected")==="true"',arg=COUNT-1)
 assert last.get_attribute('aria-selected')=='true'
 assert last.evaluate('(item)=>document.activeElement===item')
 page.get_by_role('button',name='Grid view',exact=False).click()
 page.set_viewport_size({'width':680,'height':520})
 assert last.get_attribute('aria-selected')=='true'
 last.focus()
 page.keyboard.press('Home')
 assert page.locator('.file-item[data-file-index="0"]').get_attribute('aria-selected')=='true'
 page.evaluate('document.querySelector(".file-canvas").scrollTop=1500')
 page.get_by_role('button',name='New tab (Ctrl+T or Command+T)').click()
 page.get_by_role('heading',name='Home').wait_for()
 page.get_by_role('tab',name='Large').click()
 page.get_by_role('heading',name='Large').wait_for()
 page.wait_for_timeout(100)
 assert page.evaluate('document.querySelector(".file-canvas").scrollTop')>=1300
 assert page.locator('.statusbar').inner_text().startswith('1 selected')
 page.evaluate('document.querySelector(".file-canvas").scrollTop=0')
 page.locator('.file-item[data-file-index="0"]').wait_for()
 assert page.locator('.file-item[data-file-index="0"]').get_attribute('aria-selected')=='true'
 print(json.dumps(results,indent=2))
 browser.close()

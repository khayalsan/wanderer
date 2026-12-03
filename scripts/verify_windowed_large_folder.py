"""Exercise windowed rows through the synthetic Tauri bridge, never real files."""
import os
from pathlib import Path
from playwright.sync_api import sync_playwright

COUNT = 5000
URL = os.environ.get('WANDERER_DEMO_URL', 'http://127.0.0.1:1446/')
BRIDGE = f'''
const home='/synthetic/home', large=home+'/Large', archive=large+'/Archive';
window.isTauri=true;
window.moves=[];
window.files=Array.from({{length:{COUNT}}},(_,i)=>`File ${{String(i).padStart(5,'0')}}.txt`);
const file=name=>({{name,path:large+'/'+name,kind:'file',size:12,modified:1700000000,hidden:false}});
const folder=(name,path)=>({{name,path,kind:'folder',size:null,modified:null,hidden:false}});
window.__TAURI_INTERNALS__={{invoke:async(command,args={{}})=>{{
 if(command==='list_places')return [{{name:'Home',path:home}}];
 if(command==='file_actions_available')return {{renameMove:true,trash:false,copy:false}};
 if(command==='list_folder'){{
  if(args.path===home)return {{path:home,name:'Home',parent:null,entries:[folder('Large',large)]}};
  if(args.path===large)return {{path:large,name:'Large',parent:home,entries:[folder('Archive',archive),...window.files.map(file)]}};
  if(args.path===archive)return {{path:archive,name:'Archive',parent:large,entries:[]}};
 }}
 if(command==='move_file'){{
  if(args.targetFolder!==archive)throw 'Wrong synthetic destination';
  window.moves.push(args.path);
  window.files=window.files.filter(name=>large+'/'+name!==args.path);
  return archive+'/'+args.path.split('/').pop();
 }}
 throw 'Unexpected synthetic command '+command;
}}}};
'''

def assert_positions(page):
    rows = page.locator('.file-item').evaluate_all('''items => items.map(item => ({
      index: Number(item.dataset.fileIndex), position: Number(item.getAttribute('aria-posinset')),
      size: Number(item.getAttribute('aria-setsize'))
    }))''')
    assert rows and all(row['position'] == row['index'] + 1 and row['size'] == COUNT + 1 for row in rows)
    assert [row['index'] for row in rows] == sorted(row['index'] for row in rows)

with sync_playwright() as playwright:
    browser = playwright.chromium.launch(executable_path='/usr/bin/chromium' if Path('/usr/bin/chromium').exists() else None, headless=True, args=['--no-sandbox'])
    page = browser.new_page(viewport={'width':1120,'height':740})
    page.add_init_script(BRIDGE)
    page.goto(URL)
    page.get_by_role('option', name='Large, Folder').dblclick()
    page.get_by_role('heading', name='Large').wait_for()
    first = page.locator('.file-item[data-file-index="1"]')
    first.wait_for()
    assert page.locator('.file-item').count() < 100
    assert first.get_attribute('aria-posinset') == '2'
    assert first.get_attribute('aria-setsize') == str(COUNT + 1)
    assert page.get_by_role('listbox', name='Files and folders').count() == 1
    assert_positions(page)
    page.screenshot(path='/tmp/wanderer-windowed-large.png', animations='disabled')

    first.focus()
    page.keyboard.press('Shift+End')
    last = page.locator(f'.file-item[data-file-index="{COUNT}"]')
    page.wait_for_function(f'document.querySelector(".file-item[data-file-index=\'{COUNT}\']") !== null')
    assert last.get_attribute('aria-selected') == 'true'
    assert last.get_attribute('aria-posinset') == str(COUNT + 1)
    assert last.evaluate('(item)=>document.activeElement===item')
    assert page.locator('.statusbar').inner_text().startswith(f'{COUNT} selected')
    assert page.locator('.file-item').count() < 100
    page.keyboard.press('Home')
    archive = page.locator('.file-item[data-file-index="0"]')
    archive.wait_for()
    assert archive.get_attribute('aria-selected') == 'true'
    assert archive.evaluate('(item)=>document.activeElement===item')
    page.locator('.file-canvas').evaluate('(node)=>node.scrollTop=4000')
    page.wait_for_function('Number(document.querySelector(".file-item").dataset.fileIndex) > 0')
    assert page.locator('.file-canvas').evaluate('(node)=>document.activeElement===node')
    page.keyboard.press('Home')
    archive.wait_for()
    assert archive.evaluate('(item)=>document.activeElement===item')

    page.get_by_role('button', name='Grid view', exact=False).click()
    page.set_viewport_size({'width':680,'height':520})
    archive.focus()
    page.keyboard.press('End')
    page.wait_for_function(f'document.querySelector(".file-item[data-file-index=\'{COUNT}\']") !== null')
    assert last.get_attribute('aria-selected') == 'true'
    assert last.get_attribute('aria-posinset') == str(COUNT + 1)
    assert last.get_attribute('aria-setsize') == str(COUNT + 1)
    assert last.evaluate('(item)=>document.activeElement===item')
    assert_positions(page)
    item_box, canvas_box = last.bounding_box(), page.locator('.file-canvas').bounding_box()
    assert item_box['y'] >= canvas_box['y'] and item_box['y'] + item_box['height'] <= canvas_box['y'] + canvas_box['height'] + 2
    assert page.locator('.file-item').count() < 100
    page.screenshot(path='/tmp/wanderer-windowed-grid.png', animations='disabled')
    grid_box = page.locator('.virtual-window.grid').bounding_box()
    assert grid_box['x'] + grid_box['width'] <= canvas_box['x'] + canvas_box['width'] + 2
    assert all(box['x'] + box['width'] <= canvas_box['x'] + canvas_box['width'] + 2
               for box in page.locator('.file-item').evaluate_all('items => items.map(item => { const box=item.getBoundingClientRect(); return {x:box.x,width:box.width}; })'))
    page.keyboard.press('Home')
    archive.wait_for()
    assert archive.get_attribute('aria-selected') == 'true'

    search = page.get_by_role('textbox', name='Find in this folder')
    search.fill('File 0499')
    page.get_by_role('option', name='File 04990.txt, TXT file').wait_for()
    assert page.locator('.file-item').count() == 10
    search.fill('no matches')
    page.get_by_role('heading', name='No matching files').wait_for()
    search.fill('File 0')
    page.locator('.file-item').first.wait_for()
    assert page.locator('.file-item').count() < 100
    search.fill('')
    page.locator('.file-item[data-file-index="0"]').wait_for()

    canvas = page.locator('.file-canvas')
    canvas.evaluate('(node)=>node.scrollTop=1400')
    page.wait_for_function('document.querySelector(".file-canvas").scrollTop >= 1300')
    page.get_by_role('button', name='New tab (Ctrl+T or Command+T)').click()
    page.get_by_role('heading', name='Home').wait_for()
    page.get_by_role('option', name='Large, Folder').dblclick()
    page.get_by_role('heading', name='Large').wait_for()
    page.locator('.file-canvas').evaluate('(node)=>node.scrollTop=2500')
    page.wait_for_function('document.querySelector(".file-canvas").scrollTop >= 2400')
    page.get_by_role('tab', name='Large').nth(0).click()
    page.get_by_role('heading', name='Large').wait_for()
    page.wait_for_function('document.querySelector(".file-canvas").scrollTop >= 1300')
    assert page.locator('.file-item').count() < 100
    page.get_by_role('tab', name='Large').nth(1).click()
    page.get_by_role('heading', name='Large').wait_for()
    page.wait_for_function('document.querySelector(".file-canvas").scrollTop >= 2400')
    page.get_by_role('tab', name='Large').nth(0).click()
    page.wait_for_function('document.querySelector(".file-canvas").scrollTop >= 1300')
    focused_path = page.evaluate('''() => {
      const canvas=document.querySelector('.file-canvas').getBoundingClientRect();
      return [...document.querySelectorAll('.file-item')].find(item => {
        const box=item.getBoundingClientRect();
        return box.top >= canvas.top && box.bottom <= canvas.bottom;
      })?.dataset.path;
    }''')
    assert focused_path
    focused_row = page.locator(f'.file-item[data-path="{focused_path}"]')
    focused_row.focus()
    assert page.locator('.file-canvas').evaluate('(node)=>node.scrollTop') >= 1300
    page.keyboard.press('Control+Tab')
    page.wait_for_function('document.querySelectorAll("[role=tab]")[1].getAttribute("aria-selected")==="true" && document.activeElement?.classList.contains("file-canvas")')
    page.keyboard.press('Control+Shift+Tab')
    page.wait_for_function('(path)=>document.activeElement?.dataset.path===path', arg=focused_path)

    canvas.evaluate('(node)=>node.scrollTop=0')
    page.get_by_role('button', name='List view', exact=False).click()
    source = page.get_by_role('option', name='File 00000.txt, TXT file')
    source.focus()
    page.keyboard.press('Shift+End')
    assert page.locator('.statusbar').inner_text().startswith('5000 selected')
    page.get_by_role('button', name='Move 5000 files…').click()
    page.get_by_role('dialog', name='Move files').wait_for()
    assert page.evaluate('window.moves.length') == 0
    page.get_by_role('button', name='Cancel', exact=True).click()
    assert page.evaluate('window.moves.length') == 0
    print('PASS: windowed ARIA positions, offscreen range/keyboard, grid resize, rapid filter, tab scroll and cancelled Move')
    browser.close()

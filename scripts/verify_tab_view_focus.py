"""Restore a windowed tab's selected file after view geometry changes (synthetic files)."""
import os
from pathlib import Path
from playwright.sync_api import sync_playwright

URL = os.environ.get('WANDERER_DEMO_URL', 'http://127.0.0.1:1460/')
BRIDGE = r'''
const home='/synthetic/home', large=home+'/Large';
const folder=(name,path)=>({name,path,kind:'folder',size:null,modified:null,hidden:false});
const file=i=>({name:`File ${String(i).padStart(5,'0')}.txt`,path:`${large}/File ${String(i).padStart(5,'0')}.txt`,kind:'file',size:12,modified:null,hidden:false});
window.isTauri=true;
window.files=Array.from({length:5000},(_,i)=>i);
window.__TAURI_INTERNALS__={invoke:async(command,args={})=>{
 if(command==='list_places')return [{name:'Home',path:home}];
 if(command==='file_actions_available')return {renameMove:true,trash:false};
 if(command==='list_folder'){
  if(args.path===home)return {path:home,name:'Home',parent:null,entries:[folder('Large',large)]};
  if(args.path===large)return {path:large,name:'Large',parent:home,entries:window.files.map(file)};
 }
 throw 'Unexpected synthetic command '+command;
}};
'''

def selected_file(page, index):
    canvas = page.locator('.file-canvas')
    row = page.locator(f'.file-item[data-file-index="{index + 1}"]')
    grid = page.get_by_role('button', name='Grid view', exact=False).get_attribute('aria-pressed') == 'true'
    columns = page.locator('.virtual-window.grid').evaluate('(node)=>getComputedStyle(node).gridTemplateColumns.split(" ").length') if grid else 1
    canvas.evaluate('(node, top)=>node.scrollTop=top', ((index + 1) // columns) * (134 if grid else 48) - 100)
    row.wait_for()
    row.click()
    assert row.get_attribute('aria-selected') == 'true'
    assert row.evaluate('(node)=>document.activeElement===node')
    return row

def new_large_tab(page):
    page.locator('.file-canvas').focus()
    page.keyboard.press('Control+t')
    page.get_by_role('option', name='Large, Folder').dblclick()
    page.get_by_role('heading', name='Large').wait_for()

def open_large(browser):
    page = browser.new_page(viewport={'width':1800,'height':740})
    page.add_init_script(BRIDGE)
    page.goto(URL)
    page.get_by_role('option', name='Large, Folder').dblclick()
    page.get_by_role('heading', name='Large').wait_for()
    return page

with sync_playwright() as playwright:
    browser = playwright.chromium.launch(executable_path='/usr/bin/chromium' if Path('/usr/bin/chromium').exists() else None, headless=True, args=['--no-sandbox'])
    page = open_large(browser)
    target = selected_file(page, 3000)
    saved = page.locator('.file-canvas').evaluate('(node)=>node.scrollTop')
    new_large_tab(page)
    page.get_by_role('button', name='Grid view', exact=False).click()
    page.locator('.file-canvas').focus()
    page.keyboard.press('Control+Tab')
    page.wait_for_timeout(250)
    actual = page.locator('.file-canvas').evaluate('(node)=>node.scrollTop')
    mounted = target.count() > 0
    focused = mounted and target.evaluate('(node)=>document.activeElement===node')
    if os.environ.get('EXPECT_BROKEN'):
        assert saved > actual + 10000 and not focused, (saved, actual, mounted, focused)
        print(f'REPRO: list→grid saved scroll {saved}, clamped to {actual}; selected item mounted={mounted}, focused={focused}')
    else:
        assert mounted and focused, (saved, actual, mounted, focused)
        assert target.get_attribute('aria-selected') == 'true'
        box = target.bounding_box(); canvas_box = page.locator('.file-canvas').bounding_box()
        assert box['y'] >= canvas_box['y'] and box['y'] + box['height'] <= canvas_box['y'] + canvas_box['height'] + 2
        page.screenshot(path='/tmp/wanderer-tab-view-focus-grid.png', animations='disabled')
        print('PASS: list→grid restored selected file visibility and focus')
        page.locator('.file-canvas').focus()
        page.keyboard.press('Control+Tab')
        page.locator('.file-canvas').focus()
        page.keyboard.press('Control+Tab')
        page.wait_for_function('document.activeElement?.dataset.path==="/synthetic/home/Large/File 03001.txt"')
        assert abs(page.locator('.file-canvas').evaluate('(node)=>node.scrollTop') - actual) <= 2
        page.get_by_role('tab', name='Large').nth(1).click()
        page.get_by_role('tab', name='Large').first.click()
        page.wait_for_timeout(100)
        assert page.evaluate('document.activeElement?.getAttribute("role")') == 'tab'
        print('PASS: same-layout scroll stays exact; tab-button focus is not stolen')
        page.locator('.file-canvas').focus()
        page.keyboard.press('Control+Tab')
        page.locator('.file-canvas').focus()
        page.keyboard.press('Control+Tab')
        page.keyboard.press('Control+,')
        page.get_by_role('dialog', name='Appearance').wait_for()
        page.wait_for_timeout(100)
        assert page.evaluate('document.activeElement?.closest("[role=dialog]") !== null')
        page.keyboard.press('Escape')
        print('PASS: settings dialog keeps focus during pending tab restoration')

        opposite = open_large(browser)
        opposite.get_by_role('button', name='Grid view', exact=False).click()
        selected_file(opposite, 3000)
        new_large_tab(opposite)
        opposite.get_by_role('button', name='List view', exact=False).click()
        opposite.locator('.file-canvas').focus()
        opposite.keyboard.press('Control+Tab')
        row = opposite.locator('.file-item[data-file-index="3001"]')
        opposite.wait_for_function('document.activeElement?.dataset.path==="/synthetic/home/Large/File 03001.txt"')
        assert row.get_attribute('aria-selected') == 'true'
        print('PASS: grid→list restores the selected file')

        resized = open_large(browser)
        resized.set_viewport_size({'width':850,'height':600})
        resized.get_by_role('button', name='Grid view', exact=False).click()
        selected_file(resized, 3000)
        new_large_tab(resized)
        resized.set_viewport_size({'width':1800,'height':740})
        resized.locator('.file-canvas').focus()
        resized.keyboard.press('Control+Tab')
        resized.wait_for_function('document.activeElement?.dataset.path==="/synthetic/home/Large/File 03001.txt"')
        assert resized.locator('.file-item[data-file-index="3001"]').get_attribute('aria-selected') == 'true'
        print('PASS: grid resize restores the selected file')

        missing = open_large(browser)
        selected_file(missing, 3000)
        new_large_tab(missing)
        missing.evaluate('window.files=window.files.filter(index=>index!==3001)')
        missing.locator('.file-canvas').focus()
        missing.keyboard.press('Control+Tab')
        missing.wait_for_function('document.querySelector(".statusbar")?.innerText.startsWith("4999 items")')
        assert missing.get_by_role('option', name='File 03001.txt, TXT file').count() == 0
        assert missing.evaluate('document.activeElement===document.querySelector(".file-canvas") || document.activeElement===document.body')
        print('PASS: removed selected file falls back safely after refresh')
    browser.close()

"""Exercise sorting and keyboard navigation in the clearly synthetic browser workspace."""
import os
from pathlib import Path
from playwright.sync_api import sync_playwright

url=os.environ.get('WANDERER_DEMO_URL','http://127.0.0.1:1420/')
with sync_playwright() as playwright:
    browser=playwright.chromium.launch(executable_path='/usr/bin/chromium' if Path('/usr/bin/chromium').exists() else None,headless=True,args=['--no-sandbox'])
    page=browser.new_page(viewport={'width':1120,'height':740})
    page.goto(url)
    page.get_by_role('heading',name='Northstar').wait_for()
    names=lambda: page.locator('.file-item .file-name').all_text_contents()
    assert names()==['Assets','Concepts','Color study.png','Northstar brief.pdf','Project notes.md','Schedule.csv']
    note=page.get_by_role('option',name='Project notes.md, MD file')
    note.click()
    page.get_by_role('button',name='Sort by Date modified').click()
    assert page.get_by_role('combobox',name='Sort files by').input_value()=='modified'
    assert note.get_attribute('aria-selected')=='true'
    page.get_by_role('button',name='Sort by Size').click()
    assert names()[:2]==['Assets','Concepts']
    assert names()[2:]==['Color study.png','Northstar brief.pdf','Schedule.csv','Project notes.md']
    assert note.get_attribute('aria-selected')=='true'
    page.get_by_role('button',name='Grid view',exact=False).click()
    columns=page.locator('.file-items.grid').evaluate('(grid)=>getComputedStyle(grid).gridTemplateColumns.split(/\\s+/).length')
    assert columns>1
    first=page.get_by_role('option',name='Assets, Folder')
    first.focus()
    page.keyboard.press('ArrowDown')
    assert page.locator('.file-item[aria-selected="true"] .file-name').inner_text()==names()[columns]
    page.keyboard.type('pr')
    assert page.get_by_role('option',name='Project notes.md, MD file').get_attribute('aria-selected')=='true'
    assert page.evaluate('document.activeElement?.getAttribute("aria-label")')=='Project notes.md, MD file'
    page.get_by_role('textbox',name='Find in this folder').fill('notes')
    assert note.is_visible()
    note.click()
    page.get_by_role('button',name='New tab (Ctrl+T or Command+T)').click()
    page.get_by_role('heading',name='Home').wait_for()
    assert page.get_by_role('combobox',name='Sort files by').input_value()=='name'
    page.get_by_role('tab',name='Northstar').click()
    page.get_by_role('heading',name='Northstar').wait_for()
    assert page.get_by_role('combobox',name='Sort files by').input_value()=='size'
    assert page.get_by_role('textbox',name='Find in this folder').input_value()=='notes'
    assert note.get_attribute('aria-selected')=='true'
    page.get_by_role('textbox',name='Find in this folder').fill('')
    page.get_by_role('option',name='Assets, Folder').dblclick()
    page.get_by_role('heading',name='Assets').wait_for()
    page.get_by_role('button',name='Parent folder',exact=False).focus()
    page.keyboard.press('Alt+ArrowLeft')
    page.get_by_role('heading',name='Northstar').wait_for()
    page.keyboard.press('Alt+ArrowRight')
    page.get_by_role('heading',name='Assets').wait_for()
    page.get_by_role('button',name='Back',exact=False).click()
    page.get_by_role('button',name='List view',exact=False).click()
    page.screenshot(path='/tmp/wanderer-sort-light.png')
    page.get_by_role('button',name='Settings',exact=False).click()
    page.locator('.theme-option input[value="dark"]').check()
    page.locator('.islands-setting input').check()
    page.get_by_role('button',name='Close settings').click()
    page.screenshot(path='/tmp/wanderer-sort-dark-islands.png')
    page.set_viewport_size({'width':660,'height':480})
    page.get_by_role('button',name='Close details').click()
    page.wait_for_timeout(400)
    page.screenshot(path='/tmp/wanderer-sort-narrow.png')
    print('PASS: synthetic sort columns, selection, spatial grid arrows, typeahead, tab sort restoration, Alt history and narrow appearance')
    browser.close()

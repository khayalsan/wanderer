"""Exercise keyboard focus, pane exposure, names, status and reduced motion in the synthetic UI."""
import os
from pathlib import Path
from playwright.sync_api import sync_playwright

OUTPUT = Path(os.environ.get('WANDERER_EVIDENCE', '/tmp/wanderer-accessibility-evidence'))
OUTPUT.mkdir(parents=True, exist_ok=True)
with sync_playwright() as playwright:
    browser = playwright.chromium.launch(executable_path='/usr/bin/chromium', headless=True, args=['--no-sandbox'])
    page = browser.new_page(viewport={'width':1160,'height':760})
    page.goto(os.environ.get('WANDERER_DEMO_URL','http://127.0.0.1:1443/'))
    page.get_by_role('heading',name='Northstar').wait_for()
    assert page.get_by_role('status').inner_text().startswith('Northstar:')
    page.get_by_role('button',name='Hide details (Ctrl+I)').click()
    inspector = page.locator('.inspector')
    assert inspector.get_attribute('inert') is not None
    assert not page.evaluate("(document.querySelector('.inspector button').focus(), document.activeElement === document.querySelector('.inspector button'))")
    page.get_by_role('button',name='Show details (Ctrl+I)').click()
    inspector.get_by_role('button',name='Close details').focus()
    page.keyboard.press('Enter')
    assert inspector.get_attribute('inert') is not None
    page.wait_for_function("document.activeElement?.getAttribute('aria-label')?.startsWith('Show details')")
    page.get_by_role('button',name='Show details (Ctrl+I)').click()
    place = page.get_by_role('button',name='Home',exact=True)
    place.focus(); page.keyboard.press('Control+b')
    assert page.locator('.sidebar').get_attribute('inert') is not None
    page.wait_for_function("document.activeElement?.getAttribute('aria-label')?.startsWith('Show sidebar')")
    page.keyboard.press('Control+b')
    search = page.get_by_role('textbox',name='Find in this folder')
    search.fill('no-such-file')
    assert page.get_by_role('status').inner_text() == '0 matching items in Northstar'
    search.fill(''); search.press('Escape')
    canvas = page.locator('.file-canvas'); canvas.focus()
    page.keyboard.press('Tab')
    canvas.focus()
    assert page.evaluate("getComputedStyle(document.querySelector('.file-canvas')).outlineStyle") == 'solid'
    active_tab = page.get_by_role('tab', selected=True)
    assert active_tab.get_attribute('aria-controls') == canvas.get_attribute('id')
    assert canvas.get_attribute('aria-labelledby') == active_tab.get_attribute('id')
    page.get_by_role('button',name='New tab (Ctrl+T or Command+T)').click()
    page.get_by_role('heading',name='Home').wait_for()
    tabs = page.get_by_role('tab')
    assert all(page.locator('#'+tab.get_attribute('aria-controls')).count()==1 for tab in tabs.all())
    tabs.last.focus(); page.keyboard.press('ArrowLeft')
    assert tabs.first.get_attribute('aria-selected') == 'true'
    assert page.evaluate('document.activeElement?.getAttribute("role")') == 'tab'
    tabs.last.click()
    page.get_by_role('button',name='Settings (Ctrl+,)').click()
    assert page.get_by_role('dialog',name='Appearance').is_visible()
    page.keyboard.press('Escape')
    page.wait_for_function("document.activeElement?.getAttribute('aria-label') === 'Settings (Ctrl+,)'" )
    page.locator('.file-canvas').focus()
    page.screenshot(path=str(OUTPUT/'focus-light.png'),animations='disabled')
    page.get_by_role('button',name='Settings (Ctrl+,)').click()
    page.locator('input[name="appearance-theme"][value="dark"]').check()
    page.get_by_role('switch',name='Islands').check()
    page.keyboard.press('Escape')
    page.set_viewport_size({'width':660,'height':480})
    page.emulate_media(reduced_motion='reduce')
    page.locator('.file-canvas').focus()
    assert page.evaluate("getComputedStyle(document.querySelector('.file-canvas')).outlineStyle") == 'solid'
    assert page.evaluate("getComputedStyle(document.querySelector('.file-item')).transitionDuration") in ('1e-05s','0.00001s','0s')
    assert page.evaluate("getComputedStyle(document.querySelector('.workspace')).transitionDuration") in ('1e-05s','0.00001s','0s')
    item = page.locator('.file-item').first
    box = item.bounding_box(); page.mouse.move(box['x']+box['width']/2,box['y']+box['height']/2); page.mouse.down()
    assert page.evaluate("getComputedStyle(document.querySelector('.file-item:active')).transform") == 'none'
    page.mouse.up()
    page.get_by_role('button',name='Hide details (Ctrl+I)').click()
    assert page.locator('.inspector').get_attribute('inert') is not None
    page.keyboard.press('Tab')
    page.locator('.file-canvas').focus()
    assert page.evaluate("getComputedStyle(document.querySelector('.file-canvas')).outlineStyle") == 'solid'
    page.screenshot(path=str(OUTPUT/'focus-dark-narrow.png'),animations='disabled')
    mac_page = browser.new_page()
    mac_page.add_init_script("Object.defineProperty(navigator, 'platform', { get: () => 'MacIntel' })")
    mac_page.goto(os.environ.get('WANDERER_DEMO_URL','http://127.0.0.1:1443/'))
    mac_page.get_by_role('heading',name='Northstar').wait_for()
    assert mac_page.get_by_role('button',name='Hide details (⌘I)').count() == 1
    assert mac_page.get_by_role('button',name='Hide sidebar (⌘B)').count() == 1
    browser.close()
print(f'PASS: synthetic pane focus/inert, platform names, status, settings return and reduced motion; {OUTPUT}')

"""Synthetic Linux/Windows frontend check. Does not write or launch an AppImage."""
import os
from pathlib import Path

from playwright.sync_api import sync_playwright

BRIDGE = r'''
const home = '/synthetic/home', out = home + '/Output';
const file = name => ({name, path: home + '/' + name, kind: 'file', size: 12, modified: null, hidden: false});
const output = {name: 'Output', path: out, kind: 'folder', size: null, modified: null, hidden: false};
window.isTauri = true;
window.desktopRequests = [];
window.__TAURI_INTERNALS__ = {
  metadata: {currentWindow: {label: 'main'}, currentWebview: {label: 'main'}},
  transformCallback: () => 1,
  invoke: async (command, args={}) => {
  if (command === 'list_places') return [{name: 'Home', path: home}];
  if (command === 'list_folder') return args.path === out
    ? {path: out, name: 'Output', parent: home, entries: []}
    : {path: home, name: 'Home', parent: null, entries: [output, file('Test App.AppImage'), file('Notes.txt')]};
  if (command === 'create_appimage_desktop') {
    window.desktopRequests.push(args);
    if (args.newName === 'Taken.desktop') throw 'A file with that name already exists';
    return args.targetFolder + '/' + args.newName;
  }
  if (command.endsWith('_available')) return false;
  throw 'Unexpected ' + command;
}};
'''

def run(browser, platform):
    page = browser.new_page(user_agent=platform, viewport={"width": 1200, "height": 900})
    page.set_default_timeout(8000)
    page.add_init_script(BRIDGE)
    page.goto(os.environ.get("WANDERER_DEMO_URL", "http://127.0.0.1:1462/"))
    image = page.locator(".file-item", has_text="Test App.AppImage")
    other = page.locator(".file-item", has_text="Notes.txt")
    other.click(button="right")
    menu = page.get_by_role("menu")
    menu.wait_for()
    assert menu.get_by_role("menuitem", name="Create .desktop file").count() == 0
    page.keyboard.press("Escape")
    image.click(button="right")
    create = menu.get_by_role("menuitem", name="Create .desktop file")
    if platform == "Windows":
        menu.wait_for()
        assert create.count() == 0
        page.close()
        return
    create.click()
    dialog = page.get_by_role("dialog", name="Create .desktop file")
    name = dialog.get_by_role("textbox", name="File name")
    assert name.input_value() == "Test App.desktop"
    page.keyboard.press("Escape")
    assert page.evaluate("desktopRequests.length") == 0
    image.focus()
    page.keyboard.press("Shift+F10")
    create.click()
    dialog.get_by_role("button", name="Output").click()
    dialog.locator(".destination-path").get_by_text("/synthetic/home/Output").wait_for()
    name.fill("Taken.desktop")
    dialog.get_by_role("button", name="Create file").click()
    dialog.get_by_role("alert").get_by_text("A file with that name already exists").wait_for()
    name.fill("Custom.desktop")
    dialog.get_by_role("button", name="Create file").click()
    dialog.wait_for(state="hidden")
    assert page.evaluate("desktopRequests.at(-1)") == {
        "path": "/synthetic/home/Test App.AppImage",
        "targetFolder": "/synthetic/home/Output",
        "newName": "Custom.desktop",
    }
    page.get_by_role("button", name="Open split view").click()
    secondary = page.get_by_role("listbox", name="Files and folders in other pane")
    secondary.get_by_role("option", name="Test App.AppImage", exact=False).click(button="right")
    create.click()
    assert name.input_value() == "Test App.desktop"
    page.keyboard.press("Escape")
    assert page.evaluate("desktopRequests.length") == 2
    page.close()


with sync_playwright() as p:
    chromium = os.environ.get("WANDERER_CHROMIUM", "/usr/bin/chromium")
    browser = p.chromium.launch(executable_path=chromium if Path(chromium).exists() else None,
                                headless=True, args=["--no-sandbox"])
    for platform in ["Linux", "Windows"]:
        run(browser, platform)
    browser.close()

print("PASS: Linux-only context action, keyboard access, cancellation, destination selection, collision and retry")

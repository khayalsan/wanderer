"""Check file-action UI against fictional Tauri responses; this is not native IO."""
import os
from pathlib import Path
from playwright.sync_api import sync_playwright

mock = r'''
const home = "/synthetic/home";
const entry = (name, parent, kind = "file") => ({name, path: `${parent}/${name}`, kind, size: 17, modified: null, hidden: false});
const folders = {
  [home]: {path: home, name: "home", parent: null, entries: [entry("Projects", home, "folder"), entry("Archive", home, "folder"), entry("Novel draft.txt", home), entry("Existing.txt", home), entry("failed.txt", home)]},
  [`${home}/Projects`]: {path: `${home}/Projects`, name: "Projects", parent: home, entries: []},
  [`${home}/Archive`]: {path: `${home}/Archive`, name: "Archive", parent: home, entries: []},
};
window.isTauri = true;
window.__TAURI_INTERNALS__ = {invoke: async (command, args = {}) => {
  if (command === "list_places") return [{name: "Home", path: home}];
  if (command === "file_actions_available") return {renameMove: true, trash: true};
  if (command === "list_folder") {if (!folders[args.path]) throw "Outside synthetic home"; return {...folders[args.path], entries: [...folders[args.path].entries]};}
  if (["rename_file", "move_file", "trash_file"].includes(command)) {
    const source = Object.values(folders).flatMap(folder => folder.entries).find(item => item.path === args.path);
    if (!source) throw "Source file is unavailable";
    if (command === "trash_file" && source.name === "failed.txt") throw "System Trash is unavailable";
    const destination = command === "rename_file" ? args.path.slice(0, args.path.lastIndexOf("/")) : args.targetFolder;
    const name = command === "rename_file" ? args.newName : source.name;
    if (command !== "trash_file" && folders[destination].entries.some(item => item.name === name)) throw "A file with that name already exists";
    const oldFolder = folders[args.path.slice(0, args.path.lastIndexOf("/"))];
    oldFolder.entries = oldFolder.entries.filter(item => item.path !== args.path);
    if (command === "trash_file") return;
    const next = entry(name, destination);
    folders[destination].entries.push(next);
    return next.path;
  }
  throw `Unexpected command: ${command}`;
}};
'''

with sync_playwright() as playwright:
    browser = playwright.chromium.launch(executable_path=os.environ.get("PLAYWRIGHT_CHROMIUM", "/usr/bin/chromium") if Path(os.environ.get("PLAYWRIGHT_CHROMIUM", "/usr/bin/chromium")).exists() else None, headless=True, args=["--no-sandbox"])
    page = browser.new_page(viewport={"width": 1100, "height": 720})
    page.add_init_script(mock)
    page.goto(os.environ.get("WANDERER_DEMO_URL", "http://127.0.0.1:1423/"))
    page.evaluate("""() => { const badge = document.createElement('div'); badge.textContent = 'SYNTHETIC TEST FIXTURE'; badge.style.cssText = 'position:fixed;z-index:50;top:70px;right:14px;padding:7px 10px;border-radius:6px;background:#162c45;color:white;font:700 10px system-ui;letter-spacing:.08em'; document.body.append(badge); }""")
    evidence = Path(os.environ.get("WANDERER_EVIDENCE_DIR", "/tmp/wanderer-actions-evidence"))
    evidence.mkdir(parents=True, exist_ok=True)
    page.get_by_role("heading", name="home", exact=True).wait_for()
    page.get_by_role("option", name="Novel draft.txt, TXT file").click()
    page.get_by_role("textbox", name="Find in this folder").fill("txt")
    page.get_by_role("option", name="Novel draft.txt, TXT file").click()
    page.get_by_role("option", name="Novel draft.txt, TXT file").press("F2")
    dialog = page.get_by_role("dialog", name="Rename file")
    assert dialog.is_visible()
    page.keyboard.press("Control+1")
    assert dialog.is_visible(), "global workspace command acted behind modal"
    page.keyboard.press("Escape")
    assert not dialog.is_visible()
    assert page.get_by_role("textbox", name="Find in this folder").input_value() == "txt"
    assert page.get_by_role("option", name="Novel draft.txt, TXT file").get_attribute("aria-selected") == "true"
    page.get_by_role("button", name="Rename", exact=True).click()
    dialog.get_by_role("textbox", name="File name").fill("Existing.txt")
    dialog.get_by_role("button", name="Rename", exact=True).click()
    assert dialog.get_by_role("alert").inner_text() == "A file with that name already exists"
    assert page.get_by_role("option", name="Existing.txt, TXT file").count() == 1
    dialog.get_by_role("textbox", name="File name").fill("Novel revised.txt")
    dialog.get_by_role("button", name="Rename", exact=True).click()
    page.get_by_role("option", name="Novel revised.txt, TXT file").wait_for()
    assert page.get_by_role("textbox", name="Find in this folder").input_value() == "txt"
    assert page.get_by_role("option", name="Novel revised.txt, TXT file").get_attribute("aria-selected") == "true"
    page.get_by_role("button", name="Move…").click()
    dialog = page.get_by_role("dialog", name="Move file")
    dialog.get_by_role("button", name="Projects").click()
    assert dialog.get_by_text("/synthetic/home/Projects").is_visible()
    page.wait_for_timeout(250)
    page.screenshot(path=str(evidence / "file-actions-move-light.png"))
    dialog.get_by_role("button", name="Move here").click()
    page.get_by_role("option", name="Novel revised.txt, TXT file").wait_for(state="detached")
    assert page.get_by_role("textbox", name="Find in this folder").input_value() == "txt"
    page.get_by_role("textbox", name="Find in this folder").fill("")
    page.locator(".settings-button").click()
    page.locator('.theme-option input[value="dark"]').check()
    page.locator('.islands-setting input').check()
    page.get_by_role("button", name="Close settings").click()
    page.get_by_role("option", name="failed.txt, TXT file").click()
    page.get_by_role("button", name="Move to Trash…").click()
    dialog = page.get_by_role("dialog", name="Move to Trash")
    assert "failed.txt" in dialog.get_by_text("Move failed.txt").inner_text()
    page.wait_for_timeout(250)
    page.screenshot(path=str(evidence / "file-actions-trash-dark-islands.png"))
    page.set_viewport_size({"width": 600, "height": 500})
    page.screenshot(path=str(evidence / "file-actions-trash-narrow.png"))
    page.set_viewport_size({"width": 1100, "height": 720})
    dialog.get_by_role("button", name="Move to Trash", exact=True).click()
    assert dialog.get_by_role("alert").inner_text() == "System Trash is unavailable"
    assert page.get_by_role("option", name="failed.txt, TXT file").count() == 1
    dialog.get_by_role("button", name="Cancel", exact=True).click()
    page.get_by_role("option", name="Existing.txt, TXT file").click()
    page.get_by_role("button", name="Move to Trash…").click()
    page.get_by_role("dialog", name="Move to Trash").get_by_role("button", name="Move to Trash", exact=True).click()
    page.get_by_role("option", name="Existing.txt, TXT file").wait_for(state="detached")
    print("PASS: synthetic action UI, collision, modal isolation, focus, rename, move, Trash failure and success")
    windows_page = browser.new_page(viewport={"width": 1100, "height": 720})
    windows_page.add_init_script(mock.replace("{renameMove: true, trash: true}", "{renameMove: true, trash: false}"))
    windows_page.goto(os.environ.get("WANDERER_DEMO_URL", "http://127.0.0.1:1423/"))
    windows_page.evaluate("""() => { const badge = document.createElement('div'); badge.textContent = 'SYNTHETIC WINDOWS CAPABILITY TEST'; badge.style.cssText = 'position:fixed;z-index:50;top:188px;left:265px;padding:7px 10px;border-radius:6px;background:#162c45;color:white;font:700 10px system-ui;letter-spacing:.08em'; document.body.append(badge); }""")
    windows_page.get_by_role("heading", name="home", exact=True).wait_for()
    windows_page.get_by_role("option", name="Novel draft.txt, TXT file").click()
    assert windows_page.get_by_role("button", name="Rename", exact=True).is_visible()
    assert windows_page.get_by_role("button", name="Move…").is_visible()
    assert windows_page.get_by_role("button", name="Move to Trash…").count() == 0
    windows_page.get_by_role("option", name="Novel draft.txt, TXT file").press("Delete")
    assert windows_page.get_by_role("dialog", name="Move to Trash").count() == 0
    windows_page.screenshot(path=str(evidence / "file-actions-windows-capabilities.png"))
    print("PASS: synthetic Windows capability gate keeps Trash and Delete disabled")
    browser.close()

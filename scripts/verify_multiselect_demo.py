"""Synthetic browser bridge test for selection and batch UI; never performs native IO."""
import ast
import os
from pathlib import Path
from playwright.sync_api import sync_playwright

source = ast.parse(Path(__file__).with_name("verify_file_actions_demo.py").read_text())
mock = next(node.value.value for node in source.body if isinstance(node, ast.Assign) and any(isinstance(target, ast.Name) and target.id == "mock" for target in node.targets))
mock = mock.replace('name: "Archive", parent: home, entries: []', 'name: "Archive", parent: home, entries: [entry("Existing.txt", `${home}/Archive`)]')
url = os.environ.get("WANDERER_DEMO_URL", "http://127.0.0.1:1423/")
evidence = Path(os.environ.get("WANDERER_EVIDENCE_DIR", "/tmp/wanderer-multiselect-evidence"))
evidence.mkdir(parents=True, exist_ok=True)
badge = """() => { const label = document.createElement('div'); label.textContent = 'SYNTHETIC BROWSER FIXTURE'; label.style.cssText = 'position:fixed;z-index:40;top:65px;right:14px;padding:7px 10px;border-radius:6px;background:#162c45;color:white;font:700 10px system-ui;letter-spacing:.08em'; document.body.append(label); }"""
with sync_playwright() as playwright:
    browser = playwright.chromium.launch(executable_path="/usr/bin/chromium" if Path("/usr/bin/chromium").exists() else None, headless=True, args=["--no-sandbox"])
    page = browser.new_page(viewport={"width": 1100, "height": 720})
    page.add_init_script(mock)
    page.goto(url)
    page.get_by_role("heading", name="home", exact=True).wait_for()
    page.evaluate(badge)
    novel = page.get_by_role("option", name="Novel draft.txt, TXT file")
    existing = page.get_by_role("option", name="Existing.txt, TXT file")
    failed = page.get_by_role("option", name="failed.txt, TXT file")
    novel.click()
    existing.click(modifiers=["Control"])
    assert novel.get_attribute("aria-selected") == "true" and existing.get_attribute("aria-selected") == "true"
    assert page.get_by_role("heading", name="2 items selected").is_visible()
    existing.click(modifiers=["Control"])
    assert existing.get_attribute("aria-selected") == "false"
    existing.click()
    novel.click(modifiers=["Shift"])
    assert page.get_by_role("heading", name="3 items selected").is_visible()
    page.keyboard.press("Control+2")
    assert page.locator(".file-items.grid").is_visible()
    page.screenshot(path=str(evidence / "multiselect-grid-light.png"))
    page.get_by_role("button", name="Move 3 files…").click()
    dialog = page.get_by_role("dialog", name="Move files")
    page.keyboard.press("Control+1")
    assert page.locator(".file-items.grid").is_visible(), "view changed behind modal"
    dialog.get_by_role("button", name="Archive").click()
    dialog.get_by_role("button", name="Move here").click()
    results = page.get_by_role("dialog", name="Action results")
    results.get_by_text("2 of 3 completed.", exact=False).wait_for()
    assert "already exists" in results.inner_text()
    assert existing.get_attribute("aria-selected") == "true", "failed item not retained"
    assert novel.count() == 0 and failed.count() == 0
    page.screenshot(path=str(evidence / "batch-results-light.png"))
    results.get_by_role("button", name="Done").click()
    page.get_by_role("textbox", name="Find in this folder").fill("")
    page.get_by_role("option", name="Projects, Folder").focus()
    page.keyboard.press("Control+a")
    assert page.get_by_role("heading", name="3 items selected").is_visible()
    assert page.get_by_role("button", name="Move 3 files…").count() == 0, "mixed folders exposed batch Move"
    page.keyboard.press("Escape")
    assert page.get_by_role("heading", name="Nothing selected").is_visible()
    page.get_by_role("option", name="Archive, Folder").click()
    page.keyboard.press("Shift+ArrowDown")
    page.keyboard.press("Shift+ArrowDown")
    assert page.get_by_role("heading", name="3 items selected").is_visible(), "Shift+Arrow did not extend the keyboard range"
    page.locator(".settings-button").click()
    page.locator('.theme-option input[value="dark"]').check()
    page.locator('.islands-setting input').check()
    page.get_by_role("button", name="Close settings").click()
    page.screenshot(path=str(evidence / "multiselect-dark-islands.png"))
    page.set_viewport_size({"width": 660, "height": 480})
    page.screenshot(path=str(evidence / "multiselect-narrow.png"))
    trash_page = browser.new_page(viewport={"width": 1100, "height": 720})
    trash_page.add_init_script(mock)
    trash_page.goto(url)
    trash_page.get_by_role("heading", name="home", exact=True).wait_for()
    trash_page.evaluate(badge)
    trash_page.get_by_role("option", name="Existing.txt, TXT file").click()
    trash_page.get_by_role("option", name="failed.txt, TXT file").click(modifiers=["Control"])
    trash_page.get_by_role("button", name="Move 2 files to Trash…").click()
    trash_dialog = trash_page.get_by_role("dialog", name="Move to Trash")
    assert "2 files" in trash_dialog.inner_text()
    trash_dialog.get_by_role("button", name="Move to Trash", exact=True).click()
    trash_results = trash_page.get_by_role("dialog", name="Action results")
    trash_results.get_by_text("1 of 2 completed.", exact=False).wait_for()
    assert trash_page.get_by_role("option", name="failed.txt, TXT file").get_attribute("aria-selected") == "true"
    assert trash_page.get_by_role("option", name="Existing.txt, TXT file").count() == 0
    assert "System Trash is unavailable" in trash_results.inner_text()
    trash_page.screenshot(path=str(evidence / "batch-trash-results.png"))
    windows = browser.new_page(viewport={"width": 1100, "height": 720})
    windows.add_init_script(mock.replace("{renameMove: true, trash: true}", "{renameMove: true, trash: false}"))
    windows.goto(url)
    windows.get_by_role("heading", name="home", exact=True).wait_for()
    windows.get_by_role("option", name="Novel draft.txt, TXT file").click()
    windows.get_by_role("option", name="Existing.txt, TXT file").click(modifiers=["Control"])
    assert windows.get_by_role("button", name="Move 2 files…").is_visible()
    assert windows.get_by_role("button", name="Move 2 files to Trash…").count() == 0
    windows.get_by_role("option", name="Existing.txt, TXT file").press("Delete")
    assert windows.get_by_role("dialog", name="Move to Trash").count() == 0
    print("PASS: synthetic multi-select, range, toggle, grid, mixed eligibility, partial batch Move results, modal isolation, themes, narrow layout and Windows Trash gate")
    browser.close()

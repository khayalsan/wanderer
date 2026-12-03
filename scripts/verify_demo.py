"""Exercise the synthetic browser demo; this does not test Tauri commands."""
from pathlib import Path
import os
from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parent.parent
OUT = Path(os.environ.get("WANDERER_ARTIFACTS_DIR", str(ROOT / "artifacts")))
OUT.mkdir(parents=True, exist_ok=True)

with sync_playwright() as playwright:
    browser = playwright.chromium.launch(executable_path=os.environ.get("PLAYWRIGHT_CHROMIUM", "/usr/bin/chromium") if Path(os.environ.get("PLAYWRIGHT_CHROMIUM", "/usr/bin/chromium")).exists() else None, headless=True, args=["--no-sandbox"])
    page = browser.new_page(viewport={"width": 1280, "height": 800}, device_scale_factor=1, color_scheme="light")
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.goto(os.environ.get("WANDERER_DEMO_URL", "http://127.0.0.1:1420/"), wait_until="networkidle")
    page.get_by_role("heading", name="Northstar", exact=True).wait_for()
    assert page.get_by_text("SAMPLE WORKSPACE · SYNTHETIC FILES").is_visible()
    files = page.get_by_role("listbox", name="Files and folders")
    assert files.get_by_role("option").count() == 6

    page.get_by_role("option", name="Northstar brief.pdf, PDF file").click()
    assert page.get_by_role("heading", name="Northstar brief.pdf").is_visible()
    page.screenshot(path=str(OUT / "wanderer-light-list.png"))

    page.keyboard.press("Control+f")
    assert page.get_by_role("textbox", name="Find in this folder").evaluate("el => document.activeElement === el")
    page.get_by_role("textbox", name="Find in this folder").fill("missing")
    assert page.get_by_role("heading", name="No matching files").is_visible()
    page.keyboard.press("Escape")
    assert files.get_by_role("option").count() == 6
    page.locator(".file-canvas").focus()
    page.keyboard.press("ArrowDown")
    assert page.get_by_role("option", name="Assets, Folder").get_attribute("aria-selected") == "true"
    page.keyboard.press("Enter")
    page.get_by_role("heading", name="Assets", exact=True).wait_for()
    assert files.get_by_role("option").count() == 3
    page.get_by_role("button", name="Back (Ctrl+[)").click()
    page.get_by_role("heading", name="Northstar", exact=True).wait_for()

    page.get_by_role("button", name="Grid view (Ctrl+2)").click()
    assert page.locator(".file-items.grid").count() == 1
    page.emulate_media(color_scheme="dark")
    page.get_by_role("option", name="Assets, Folder").click()
    page.wait_for_timeout(200)
    page.screenshot(path=str(OUT / "wanderer-dark-grid.png"))

    page.set_viewport_size({"width": 700, "height": 680})
    page.get_by_role("button", name="Hide details (Ctrl+I)").click()
    page.wait_for_timeout(300)
    assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
    page.screenshot(path=str(OUT / "wanderer-narrow.png"))
    page.get_by_role("button", name="Show details (Ctrl+I)").click()
    assert page.locator(".inspector").is_visible()
    page.emulate_media(reduced_motion="reduce")
    assert page.locator(".workspace").evaluate("el => getComputedStyle(el).transitionDuration") in ("1e-05s", "0.00001s", "0.01ms")
    page.get_by_role("button", name="Hide sidebar (Ctrl+B)").click()
    page.get_by_role("button", name="Show sidebar (Ctrl+B)").click()
    assert not errors, errors
    print("PASS: synthetic demo load, selection/details, scoped find, empty state, keyboard navigation, history, grid, dark, narrow, reduced motion, sidebar")
    browser.close()

"""Exercise Quick Preview in the synthetic browser demo (no native file access)."""

import os
import re
from pathlib import Path

from playwright.sync_api import sync_playwright


def main():
    output = Path(os.environ.get("WANDERER_EVIDENCE", "/tmp/wanderer-preview-evidence"))
    output.mkdir(parents=True, exist_ok=True)
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(
            executable_path=os.environ.get("PLAYWRIGHT_CHROMIUM", "/usr/bin/chromium"),
            headless=True,
            args=["--no-sandbox"],
        )
        page = browser.new_page(viewport={"width": 1160, "height": 760}, device_scale_factor=1)
        page.emulate_media(color_scheme="light")
        page.goto(os.environ.get("WANDERER_DEMO_URL", "http://127.0.0.1:1422/"))
        page.get_by_role("heading", name="Northstar").wait_for()
        note = page.get_by_role("option", name=re.compile(r"^Project notes\.md,"))
        note.click()
        page.keyboard.press("Space")
        dialog = page.get_by_role("dialog", name="Project notes.md")
        dialog.wait_for()
        assert "Keep files easy to find" in dialog.locator("pre").inner_text()
        assert page.locator(".file-item.selected").get_attribute("aria-label").startswith("Project notes.md")
        page.screenshot(path=str(output / "quick-preview-light.png"), animations="disabled")
        page.keyboard.press("Escape")
        assert dialog.count() == 0
        page.wait_for_function('document.activeElement?.getAttribute("aria-label")?.startsWith("Project notes.md")')
        assert page.get_by_role("heading", name="Northstar").is_visible()

        page.get_by_role("option", name=re.compile(r"^Assets,")).dblclick()
        page.get_by_role("heading", name="Assets").wait_for()
        markup = page.get_by_role("option", name=re.compile(r"^Shape studies\.svg,"))
        markup.click()
        page.keyboard.press("Space")
        dialog = page.get_by_role("dialog", name="Shape studies.svg")
        dialog.wait_for()
        assert "<script>alert('synthetic')</script>" in dialog.locator("pre").inner_text()
        assert dialog.locator("script").count() == 0
        page.keyboard.press("Escape")

        page.get_by_role("option", name=re.compile(r"^Cover concept\.png,")).click()
        page.get_by_role("button", name=re.compile("Quick Preview")).click()
        assert page.get_by_text("No text preview available").is_visible()
        page.keyboard.press("Escape")
        assert page.get_by_role("heading", name="Assets").is_visible()
        assert page.locator(".file-item.selected").get_attribute("aria-label").startswith("Cover concept.png")

        page.get_by_role("button", name=re.compile("Settings")).click()
        page.locator('input[name="appearance-theme"][value="dark"]').check()
        page.get_by_role("switch", name=re.compile("Islands")).check()
        page.keyboard.press("Escape")
        markup.click()
        page.keyboard.press("Space")
        assert page.locator(".app-shell").get_attribute("data-palette") == "dark"
        assert page.locator(".app-shell").get_attribute("data-islands") == "true"
        page.screenshot(path=str(output / "quick-preview-dark-islands.png"), animations="disabled")
        page.keyboard.press("Escape")
        page.set_viewport_size({"width": 660, "height": 480})
        page.emulate_media(reduced_motion="reduce")
        page.get_by_role("button", name=re.compile("Quick Preview")).click()
        assert page.get_by_role("dialog", name="Shape studies.svg").is_visible()
        assert page.evaluate("getComputedStyle(document.querySelector('.quick-preview-dialog')).animationDuration") in ("1e-05s", "0.00001s", "0s")
        page.screenshot(path=str(output / "quick-preview-narrow.png"), animations="disabled")
        browser.close()
    print(f"PASS: synthetic Quick Preview keyboard, focus, inert markup, unsupported state, themes, narrow layout, reduced motion; screenshots in {output}")


if __name__ == "__main__":
    main()

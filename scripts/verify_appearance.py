"""Exercise Appearance in the synthetic browser demo, including visual captures."""
import os
from pathlib import Path
from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parent.parent
OUT = Path(os.environ.get("WANDERER_ARTIFACTS_DIR", str(ROOT / "artifacts")))
OUT.mkdir(exist_ok=True)
URL = os.environ.get("WANDERER_DEMO_URL", "http://127.0.0.1:1420/")


def css(page, selector, property_name):
    return page.locator(selector).first.evaluate(
        "(el, propertyName) => getComputedStyle(el).getPropertyValue(propertyName).trim()",
        property_name,
    )


def pane_width(page):
    return page.locator(".main-pane").evaluate("el => el.getBoundingClientRect().width")

def contrast(first, second):
    def luminance(hex_color):
        if len(hex_color) == 4:
            hex_color = "#" + "".join(channel * 2 for channel in hex_color[1:])
        channels = [int(hex_color[index:index + 2], 16) / 255 for index in (1, 3, 5)]
        linear = [value / 12.92 if value <= 0.04045 else ((value + 0.055) / 1.055) ** 2.4 for value in channels]
        return sum(weight * value for weight, value in zip((0.2126, 0.7152, 0.0722), linear))
    lighter, darker = sorted((luminance(first), luminance(second)), reverse=True)
    return (lighter + 0.05) / (darker + 0.05)


def check_palette_contrast(page):
    tokens = page.locator(".app-shell").evaluate(
        """el => Object.fromEntries(
            ['ink', 'muted', 'subtle', 'accent', 'accent-ink', 'accent-soft',
             'canvas', 'sidebar', 'inspector', 'toolbar', 'control', 'control-hover']
            .map(name => [name, getComputedStyle(el).getPropertyValue('--' + name).trim()])
        )"""
    )
    for foreground, background in (
        ("ink", "canvas"), ("muted", "canvas"), ("subtle", "canvas"),
        ("muted", "sidebar"), ("muted", "inspector"), ("subtle", "toolbar"),
        ("subtle", "control"), ("ink", "control-hover"),
        ("accent", "canvas"), ("accent-ink", "accent-soft"),
    ):
        ratio = contrast(tokens[foreground], tokens[background])
        assert ratio >= 4.5, f"{page.locator('.app-shell').get_attribute('data-palette')}: {foreground} on {background} = {ratio:.2f}"


with sync_playwright() as playwright:
    executable = os.environ.get("PLAYWRIGHT_CHROMIUM", "/usr/bin/chromium")
    browser = playwright.chromium.launch(
        executable_path=executable if Path(executable).exists() else None,
        headless=True,
        args=["--no-sandbox"],
    )
    context = browser.new_context(viewport={"width": 1280, "height": 800}, color_scheme="light")
    page = context.new_page()
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.goto(URL)
    page.get_by_role("heading", name="Northstar", exact=True).wait_for()
    assert page.locator(".app-shell").get_attribute("data-theme") == "system"
    assert page.locator(".app-shell").get_attribute("data-islands") == "false"
    check_palette_contrast(page)

    search = page.get_by_role("textbox", name="Find in this folder")
    page.get_by_role("option", name="Northstar brief.pdf, PDF file").click()
    page.screenshot(path=str(OUT / "appearance-default-light.png"))
    search.fill("brief")
    file = page.get_by_role("option", name="Northstar brief.pdf, PDF file")
    file.click()
    assert file.get_attribute("aria-selected") == "true"
    opener = page.get_by_role("button", name="Settings (Ctrl+,)")
    opener.click()
    dialog = page.get_by_role("dialog", name="Appearance")
    assert dialog.is_visible()
    page.keyboard.press("Control+b")
    assert "sidebar-collapsed" not in page.locator(".app-shell").get_attribute("class")
    page.screenshot(path=str(OUT / "appearance-settings-light.png"))
    page.keyboard.press("Escape")
    assert not dialog.count()
    assert opener.evaluate("el => document.activeElement === el")
    assert search.input_value() == "brief"
    assert file.get_attribute("aria-selected") == "true"
    assert page.get_by_role("heading", name="Northstar brief.pdf").is_visible()

    page.keyboard.press("Control+,")
    assert dialog.is_visible()
    dialog.get_by_role("radio", name="Linen").check()
    dialog.get_by_role("switch", name="Islands").check()
    assert page.locator(".app-shell").get_attribute("data-palette") == "linen"
    assert page.locator(".app-shell").get_attribute("data-islands") == "true"
    check_palette_contrast(page)
    page.keyboard.press("Escape")
    assert search.input_value() == "brief"
    assert file.get_attribute("aria-selected") == "true"
    assert page.locator(".sidebar").evaluate("el => getComputedStyle(el).borderRadius") == "13px"
    search.fill("")
    file.click()
    page.screenshot(path=str(OUT / "appearance-islands-linen.png"))

    page.get_by_role("button", name="Grid view (Ctrl+2)").click()
    opener.click()
    dialog.get_by_role("radio", name="Lagoon").check()
    page.keyboard.press("Escape")
    assert page.locator(".file-items.grid").count() == 1
    assert css(page, ".toolbar", "background-color") == "rgb(12, 32, 36)"
    check_palette_contrast(page)
    page.get_by_role("option", name="Northstar brief.pdf, PDF file").click()
    page.screenshot(path=str(OUT / "appearance-islands-lagoon-grid.png"))
    page.reload()
    page.get_by_role("heading", name="Northstar", exact=True).wait_for()
    assert page.locator(".app-shell").get_attribute("data-theme") == "lagoon"
    assert page.locator(".app-shell").get_attribute("data-islands") == "true"

    page.emulate_media(color_scheme="dark")
    opener.click()
    dialog.get_by_role("radio", name="Light").check()
    page.keyboard.press("Escape")
    assert page.locator(".app-shell").get_attribute("data-palette") == "light"
    assert css(page, ".toolbar", "background-color") == "rgb(231, 234, 240)"  # Islands frame
    assert css(page, ".search-box", "background-color") == "rgb(255, 255, 255)"
    assert css(page, ".main-pane", "background-color") == "rgb(255, 255, 255)"
    assert css(page, ".inspector", "background-color") == "rgb(250, 251, 252)"
    page.get_by_role("option", name="Northstar brief.pdf, PDF file").click()
    page.wait_for_timeout(180)
    assert css(page, ".file-item.selected", "background-color") == "rgb(230, 237, 250)"
    check_palette_contrast(page)
    opener.click()
    dialog.get_by_role("switch", name="Islands").uncheck()
    page.keyboard.press("Escape")
    assert css(page, ".toolbar", "background-color") == "rgb(248, 249, 251)"
    assert page.locator(".app-shell").get_attribute("data-islands") == "false"

    page.emulate_media(color_scheme="light")
    opener.click()
    dialog.get_by_role("radio", name="Dark").check()
    page.keyboard.press("Escape")
    assert page.locator(".app-shell").get_attribute("data-palette") == "dark"
    assert css(page, ".toolbar", "background-color") == "rgb(35, 43, 54)"
    assert css(page, ".search-box", "background-color") == "rgb(46, 56, 69)"
    assert css(page, ".main-pane", "background-color") == "rgb(28, 34, 44)"
    assert css(page, ".inspector", "background-color") == "rgb(34, 42, 53)"
    check_palette_contrast(page)
    page.get_by_role("option", name="Northstar brief.pdf, PDF file").click()
    page.wait_for_timeout(180)
    assert css(page, ".file-item.selected", "background-color") == "rgb(53, 73, 108)"
    opener.click()
    dialog.get_by_role("switch", name="Islands").check()
    page.keyboard.press("Escape")
    page.screenshot(path=str(OUT / "appearance-dark-islands.png"))

    opener.click()
    dialog.get_by_role("radio", name="System").check()
    page.keyboard.press("Escape")
    assert page.locator(".app-shell").get_attribute("data-palette") == "light"
    page.emulate_media(color_scheme="dark")
    page.wait_for_function("document.querySelector('.app-shell')?.dataset.palette === 'dark'")
    assert page.locator(".app-shell").get_attribute("data-islands") == "true"

    wide = pane_width(page)
    page.get_by_role("button", name="Hide sidebar (Ctrl+B)").click()
    page.wait_for_timeout(300)
    assert pane_width(page) > wide + 200
    page.get_by_role("button", name="Show sidebar (Ctrl+B)").click()
    page.wait_for_timeout(300)
    page.get_by_role("button", name="Hide details (Ctrl+I)").click()
    page.wait_for_timeout(300)
    assert pane_width(page) > wide + 250
    page.get_by_role("button", name="Show details (Ctrl+I)").click()
    page.wait_for_timeout(300)

    page.set_viewport_size({"width": 560, "height": 460})
    page.wait_for_timeout(300)
    assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
    assert page.locator(".inspector").evaluate("el => el.getBoundingClientRect().right <= innerWidth")
    page.screenshot(path=str(OUT / "appearance-narrow-inspector.png"))
    opener.click()
    assert dialog.evaluate("el => { const r = el.getBoundingClientRect(); return r.left >= 0 && r.right <= innerWidth && r.top >= 0 && r.bottom <= innerHeight; }")
    dialog.get_by_role("switch", name="Islands").scroll_into_view_if_needed()
    assert dialog.get_by_role("switch", name="Islands").is_visible()
    page.keyboard.press("Escape")
    narrow = pane_width(page)
    page.get_by_role("button", name="Hide sidebar (Ctrl+B)").click()
    page.wait_for_timeout(300)
    assert pane_width(page) > narrow + 50
    page.get_by_role("button", name="Hide details (Ctrl+I)").click()
    page.wait_for_timeout(300)
    assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
    page.screenshot(path=str(OUT / "appearance-narrow-islands.png"))
    page.get_by_role("button", name="Show details (Ctrl+I)").click()
    page.wait_for_timeout(300)
    assert page.locator(".inspector").evaluate("el => el.getBoundingClientRect().right <= innerWidth")
    page.emulate_media(reduced_motion="reduce")
    assert css(page, ".workspace", "transition-duration") in ("1e-05s", "0.00001s", "0.01ms")
    opener.click()
    assert css(page, ".switch-track", "transition-duration") in ("1e-05s", "0.00001s", "0.01ms")
    page.keyboard.press("Escape")

    page.evaluate("localStorage.setItem('wanderer.appearance.v1', '{bad')")
    page.reload()
    page.get_by_role("heading", name="Northstar", exact=True).wait_for()
    assert page.locator(".app-shell").get_attribute("data-theme") == "system"
    assert page.locator(".app-shell").get_attribute("data-islands") == "false"
    page.evaluate("localStorage.setItem('wanderer.appearance.v1', JSON.stringify({theme:'old',islands:true}))")
    page.reload()
    page.get_by_role("heading", name="Northstar", exact=True).wait_for()
    assert page.locator(".app-shell").get_attribute("data-theme") == "system"
    assert page.locator(".app-shell").get_attribute("data-islands") == "true"
    assert not errors, errors
    print("PASS: settings focus/shortcut, live independent themes and Islands, OS override and tracking, reload persistence, narrow panes, reduced motion, invalid saved settings")
    browser.close()

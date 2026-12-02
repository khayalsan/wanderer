"""Exercise the UI's Tauri command boundary with synthetic responses, not a native app."""
import os
from pathlib import Path
from playwright.sync_api import sync_playwright

mock = r'''
const home = "/synthetic/home";
const file = (name, path, kind) => ({name, path: `${path}/${name}`, kind, size: null, modified: null, hidden: false});
const folders = {
  [home]: {path: home, name: "home", parent: null, entries: [file("Projects", home, "folder")]},
  [`${home}/Projects`]: {path: `${home}/Projects`, name: "Projects", parent: home, entries: []},
  [`${home}/Documents`]: {path: `${home}/Documents`, name: "Documents", parent: home, entries: []},
};
window.isTauri = true;
window.__TAURI_INTERNALS__ = {
  invoke: async (command, args) => {
    if (command === "list_places") return [
      {name: "Home", path: home}, {name: "Documents", path: `${home}/Documents`},
      {name: "Restricted", path: `${home}/Restricted`},
    ];
    if (command === "list_folder") {
      if (args.path.endsWith("Projects")) await new Promise(resolve => setTimeout(resolve, 120));
      if (args.path.endsWith("Restricted")) throw "Permission denied for this folder";
      if (!folders[args.path]) throw "Outside synthetic home";
      return folders[args.path];
    }
    throw `Unexpected command: ${command}`;
  },
};
'''

with sync_playwright() as playwright:
    browser = playwright.chromium.launch(executable_path=os.environ.get("PLAYWRIGHT_CHROMIUM", "/usr/bin/chromium") if Path(os.environ.get("PLAYWRIGHT_CHROMIUM", "/usr/bin/chromium")).exists() else None, headless=True, args=["--no-sandbox"])
    page = browser.new_page(viewport={"width": 1100, "height": 700})
    page.add_init_script(mock)
    page.goto(os.environ.get("WANDERER_DEMO_URL", "http://127.0.0.1:1420/"))
    page.get_by_role("heading", name="home", exact=True).wait_for()
    assert page.get_by_text("LOCAL FILES").is_visible()
    assert page.get_by_role("navigation", name="Current folder").get_by_role("button").count() == 1
    page.get_by_role("option", name="Projects, Folder").dblclick()
    page.get_by_role("button", name="Documents", exact=True).click()
    page.get_by_role("heading", name="Documents", exact=True).wait_for()
    page.wait_for_timeout(160)
    assert page.get_by_role("heading", name="Documents", exact=True).is_visible(), "stale response replaced latest folder"
    page.get_by_role("button", name="Restricted", exact=True).click()
    assert page.get_by_role("heading", name="Unable to open folder").is_visible()
    assert page.locator(".state-view p").inner_text() == "Permission denied for this folder"
    page.locator(".sidebar").get_by_role("button", name="Home", exact=True).click()
    page.get_by_role("heading", name="home", exact=True).wait_for()
    print("PASS: synthetic Tauri bridge, home-only breadcrumbs, latest navigation wins, permission state and recovery")
    browser.close()

// Run after npm ci. This never writes to the bundle's default icon directory.
import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { fileURLToPath } from "node:url";
import { join } from "node:path";

const variants = JSON.parse(readFileSync(new URL("../assets/logo-colors.json", import.meta.url), "utf8"));
const original = readFileSync(new URL("../assets/wanderer-icon.svg", import.meta.url), "utf8");
const cli = new URL("../node_modules/@tauri-apps/cli/tauri.js", import.meta.url);
const destination = new URL("../src-tauri/icons/shortcut/", import.meta.url);
const scratch = mkdtempSync(join(tmpdir(), "wanderer-icons-"));
try {
  mkdirSync(destination, { recursive: true });
  for (const [id, { colors: [tab, top, bottom] }] of Object.entries(variants)) {
    const svg = original.replace("#d9e5f6", tab).replace("#91addb", top).replace("#7192c8", bottom);
    const input = join(scratch, id + ".svg");
    const output = join(scratch, id);
    writeFileSync(input, svg);
    execFileSync(process.execPath, [fileURLToPath(cli), "icon", "--output", output, input], { stdio: "ignore" });
    copyFileSync(join(output, "icon.ico"), new URL(id + ".ico", destination));
  }
} finally {
  rmSync(scratch, { recursive: true, force: true });
}

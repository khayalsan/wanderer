import { readdirSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../src/", import.meta.url));
const runtimeExtension = /\.(?:[cm]?[jt]s|[jt]sx)$/i;
const declaration = /\.d\.[cm]?ts$/i;
const byStem = new Map();

function scan(directory, relative) {
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    const name = relative + entry.name;
    if (entry.isDirectory()) {
      scan(join(directory, entry.name), name + "/");
    } else if (entry.isFile() && runtimeExtension.test(name) && !declaration.test(name)) {
      // Vite resolves an extensionless import on a case-insensitive
      // filesystem even when the two candidates have different extensions.
      const stem = name.replace(runtimeExtension, "").toLowerCase();
      const files = byStem.get(stem) ?? [];
      files.push(name);
      byStem.set(stem, files);
    }
  }
}

scan(root, "src/");
const conflicts = [...byStem.entries()].filter(([, files]) => files.length > 1);
if (conflicts.length) {
  console.error("Ambiguous module names on case-insensitive filesystems:");
  for (const [stem, files] of conflicts.sort(([a], [b]) => a.localeCompare(b))) {
    console.error(`  ${stem}: ${files.sort().join(", ")}`);
  }
  console.error("Rename one file in each group to a distinct base name and update its imports.");
  process.exitCode = 1;
}

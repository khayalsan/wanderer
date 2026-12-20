export type Entry = { name: string; path: string; kind: "folder" | "file" | "link"; size: number | null; modified: number | null; hidden: boolean };
export type Folder = { path: string; name: string; parent: string | null; entries: Entry[] };
export type Place = { name: string; path: string; mount?: boolean };

const root = "/Wanderer Demo";
const stamp = (day: number) => Math.floor(new Date(2026, 10, day, 14).getTime() / 1000);
const entry = (name: string, parent: string, kind: Entry["kind"], size: number | null, day: number): Entry => ({
  name, path: `${parent}/${name}`, kind, size, modified: stamp(day), hidden: name.startsWith("."),
});

export const demoPlaces: Place[] = [
  { name: "Home", path: root },
  { name: "Documents", path: `${root}/Documents` },
  { name: "Downloads", path: `${root}/Downloads` },
];

const folders: Record<string, Folder> = {
  [root]: {
    path: root, name: "Home", parent: null,
    entries: [
      entry("Documents", root, "folder", null, 27),
      entry("Downloads", root, "folder", null, 29),
      entry("Projects", root, "folder", null, 30),
      entry("Read me.md", root, "file", 2304, 30),
    ],
  },
  [`${root}/Documents`]: {
    path: `${root}/Documents`, name: "Documents", parent: root,
    entries: [
      entry("Field Notes", `${root}/Documents`, "folder", null, 28),
      entry("Design principles.pdf", `${root}/Documents`, "file", 2481200, 26),
      entry("Meeting notes.md", `${root}/Documents`, "file", 4210, 24),
      entry("Reference sketch.png", `${root}/Documents`, "file", 1843000, 23),
    ],
  },
  [`${root}/Downloads`]: {
    path: `${root}/Downloads`, name: "Downloads", parent: root,
    entries: [
      entry("Sample archive.zip", `${root}/Downloads`, "file", 5492230, 29),
      entry("Typeface specimen.pdf", `${root}/Downloads`, "file", 928490, 27),
    ],
  },
  [`${root}/Projects`]: {
    path: `${root}/Projects`, name: "Projects", parent: root,
    entries: [
      entry("Northstar", `${root}/Projects`, "folder", null, 30),
      entry("Silverline", `${root}/Projects`, "folder", null, 21),
      entry("Project index.md", `${root}/Projects`, "file", 3900, 29),
    ],
  },
  [`${root}/Projects/Northstar`]: {
    path: `${root}/Projects/Northstar`, name: "Northstar", parent: `${root}/Projects`,
    entries: [
      entry("Assets", `${root}/Projects/Northstar`, "folder", null, 30),
      entry("Concepts", `${root}/Projects/Northstar`, "folder", null, 28),
      entry("Northstar brief.pdf", `${root}/Projects/Northstar`, "file", 428340, 28),
      entry("Color study.png", `${root}/Projects/Northstar`, "file", 1521000, 26),
      entry("Schedule.csv", `${root}/Projects/Northstar`, "file", 7640, 25),
      entry("Project notes.md", `${root}/Projects/Northstar`, "file", 3120, 29),
    ],
  },
  [`${root}/Projects/Northstar/Assets`]: {
    path: `${root}/Projects/Northstar/Assets`, name: "Assets", parent: `${root}/Projects/Northstar`,
    entries: [
      entry("Shape studies.svg", `${root}/Projects/Northstar/Assets`, "file", 16520, 30),
      entry("Cover concept.png", `${root}/Projects/Northstar/Assets`, "file", 2284300, 29),
      entry("Type samples.pdf", `${root}/Projects/Northstar/Assets`, "file", 582400, 28),
    ],
  },
  [`${root}/Projects/Northstar/Concepts`]: { path: `${root}/Projects/Northstar/Concepts`, name: "Concepts", parent: `${root}/Projects/Northstar`, entries: [] },
  [`${root}/Projects/Silverline`]: { path: `${root}/Projects/Silverline`, name: "Silverline", parent: `${root}/Projects`, entries: [] },
  [`${root}/Documents/Field Notes`]: { path: `${root}/Documents/Field Notes`, name: "Field Notes", parent: `${root}/Documents`, entries: [] },
};

export const demoStart = `${root}/Projects/Northstar`;
export const demoFolder = (path: string): Folder => {
  const folder = folders[path];
  if (!folder) throw new Error("This sample folder is unavailable");
  return folder;
};

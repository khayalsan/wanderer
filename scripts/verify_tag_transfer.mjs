import assert from "node:assert/strict";
import { test } from "node:test";
import { serializeTagTransfer } from "../src/tagTransfer.ts";

const id = (n) => n.toString(16).padStart(32, "0");
const catalog = (tags = [], assignments = []) => ({ version: 1, tags, assignments });

const syntheticTags = Object.freeze([
  Object.freeze({ id: id(7), name: "\uFEFF\u2009 Review \u3000" }),
  Object.freeze({ id: id(8), name: "仕事 🌙" }),
]);

test("both platforms serialize the same stable IDs and trimmed labels into the exact envelope", () => {
  for (const platform of ["linux", "windows"]) {
    const value = Object.freeze(catalog(syntheticTags, Object.freeze([])));
    const result = serializeTagTransfer(platform, value);
    assert.equal(result.kind, "ready");
    assert.deepEqual(JSON.parse(result.json), {
      format: "wanderer-tags-transfer",
      version: 1,
      source: "1.5.0",
      platform,
      catalog: catalog([
        { id: id(7), name: "Review" },
        { id: id(8), name: "仕事 🌙" },
      ]),
    });
    assert.deepEqual(serializeTagTransfer(platform, value), result);
    assert.equal(value.tags[0].name, "\uFEFF\u2009 Review \u3000");
  }
});

test("valid empty is explicit; malformed, future and unknown platform data are rejected", () => {
  const valid = serializeTagTransfer("linux", catalog());
  assert.equal(valid.kind, "ready");
  assert.deepEqual(JSON.parse(valid.json).catalog, catalog());
  for (const bad of [
    null, undefined, '{"version":1,"tags":[],"assignments":[]}', [], {},
    { version: 1, tags: [] },
    { ...catalog(), version: "1" },
    { ...catalog(), version: 1.5 },
    { ...catalog(), platform: "windows" },
    { ...catalog(), extra: "no" },
  ]) {
    assert.deepEqual(serializeTagTransfer("linux", bad), { kind: "invalid-catalog" });
  }
  assert.deepEqual(serializeTagTransfer("linux", { ...catalog(), version: 2 }), { kind: "unsupported-version" });
  for (const invalid of ["Linux", "win32", "macos", "", null, new String("linux")]) {
    assert.deepEqual(serializeTagTransfer(invalid, catalog()), { kind: "unsupported-platform" });
  }
});

test("nonempty assignment payloads never produce JSON or inspect identity/path data", () => {
  const linux = {
    path: "/synthetic/not-an-authority.txt",
    filesystemId: "10000000000000000000000000000000",
    objectId: "00000001:00000002:3478",
    birth: "1700000000",
    isDirectory: false,
  };
  const windows = {
    path: "C:\\fixture\\synthetic.txt",
    volumeGuid: "synthetic",
    volumeSerial: "101",
    fileId: [12, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 9],
    creationTime: "-20",
    isDirectory: false,
  };
  for (const [platform, identity] of [["linux", linux], ["windows", windows]]) {
    const value = catalog(syntheticTags, [{ id: id(9), name: "fixture", identity, tagIds: [id(7)] }]);
    assert.deepEqual(serializeTagTransfer(platform, value), { kind: "references-not-supported" });
  }
  let observed = 0;
  const assignment = [];
  Object.defineProperty(assignment, "0", { enumerable: true, get: () => { observed++; throw Error("not metadata"); } });
  assert.deepEqual(serializeTagTransfer("linux", catalog([], assignment)), { kind: "references-not-supported" });
  assert.equal(observed, 0);
  assert.deepEqual(serializeTagTransfer("linux", catalog([], {})), { kind: "invalid-catalog" });
  assert.deepEqual(serializeTagTransfer("linux", catalog([], Object.assign([], { hidden: "not V1" }))), { kind: "invalid-catalog" });
});

test("bounds, duplicate IDs/names, invalid Unicode and unknown tag metadata reject atomically", () => {
  const valid = (n) => ({ id: id(n), name: `Synthetic ${n}` });
  assert.equal(serializeTagTransfer("linux", catalog(Array.from({ length: 64 }, (_, i) => valid(i)))).kind, "ready");
  assert.deepEqual(serializeTagTransfer("linux", catalog(Array(65))), { kind: "too-large" });
  const padded = { id: id(0), name: " ".repeat(1_000_000) + "Would trim to a valid label" };
  assert.deepEqual(serializeTagTransfer("linux", catalog([padded])), { kind: "too-large" });
  assert.equal(serializeTagTransfer("linux", catalog([{ id: id(0), name: "🌙".repeat(16) }])).kind, "ready");
  for (const tags of [
    [{ id: id(0), name: "🌙".repeat(17) }],
    [{ id: id(0), name: "lone \ud800 surrogate" }],
    [{ id: id(0), name: "bad\u0000value" }],
    [{ id: id(0), name: "\uFEFF " }],
    [{ id: "A".repeat(32), name: "invalid ID" }],
    [{ id: id(0) + "\n", name: "invalid ID" }],
    [valid(1), { id: id(1), name: "Different" }],
    [valid(1), { id: id(2), name: " SYNTHETIC 1 " }],
    [{ ...valid(1), color: "#aabbcc" }],
    [{ ...valid(1), path: "/synthetic/never-exported" }],
    [Object.assign(valid(1), { [Symbol("unknown")]: "reject" })],
    [Object.create(valid(1))],
    [valid(1), null],
    Array(1),
  ]) {
    assert.deepEqual(serializeTagTransfer("linux", catalog(tags)), { kind: "invalid-catalog" });
  }
});

test("rejects accessors and object hooks rather than evaluating them", () => {
  let called = 0;
  const hooked = Object.defineProperty({ id: id(1) }, "name", { enumerable: true, get: () => { called++; return "forbidden"; } });
  assert.deepEqual(serializeTagTransfer("linux", catalog([hooked])), { kind: "invalid-catalog" });
  const catalogHook = Object.defineProperty({ version: 1, tags: [] }, "assignments", {
    enumerable: true, get: () => { called++; return []; },
  });
  assert.deepEqual(serializeTagTransfer("linux", catalogHook), { kind: "invalid-catalog" });
  const spoof = { id: id(2), name: "Synthetic", toJSON() { called++; return { path: "/not-exported" }; } };
  assert.deepEqual(serializeTagTransfer("windows", catalog([spoof])), { kind: "invalid-catalog" });
  assert.equal(called, 0);
});

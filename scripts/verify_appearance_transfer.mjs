import assert from "node:assert/strict";
import { test } from "node:test";
import { themes } from "../src/appearance.ts";
import palettes from "../assets/logo-colors.json" with { type: "json" };
import {
  MAX_LEGACY_APPEARANCE_BYTES,
  serializeAppearanceTransfer,
} from "../src/appearanceTransfer.ts";

function serialize(platform, appearance, logo) {
  const output = serializeAppearanceTransfer(platform, appearance, logo);
  assert.equal(output.kind, "ready");
  return JSON.parse(output.json);
}

test("projects explicit saved appearance onto the exact Rust bridge envelope", () => {
  const raw = JSON.stringify({
    theme: "catppuccin-latte",
    islands: false,
    thumbnails: false,
    automaticFolderSizes: true,
    custom: { text: "#abcdef" },
    pins: ["/home/synthetic/private"],
    tokens: ["omitted"],
  });
  const first = serializeAppearanceTransfer("linux", raw, "olive");
  const second = serializeAppearanceTransfer("linux", raw, "olive");
  assert.deepEqual(first, second);
  assert.deepEqual(serialize("linux", raw, "olive"), {
    format: "wanderer-transfer",
    version: 1,
    source: "1.5.0",
    platform: "linux",
    appearance: { theme: "catppuccin-latte", layout: "joined", logo: "olive" },
  });
  assert.doesNotMatch(first.json, /#abcdef|private|omitted|automaticFolderSizes|thumbnails/);
});

test("all shared theme and logo IDs are kept and Custom is represented only by ID", () => {
  assert.equal(Object.keys(palettes).length, 12);
  for (const theme of themes) {
    assert.deepEqual(
      serialize("windows", JSON.stringify({ theme }), null).appearance,
      { theme },
    );
  }
  for (const logo of Object.keys(palettes)) {
    assert.deepEqual(serialize("windows", null, logo).appearance, { logo });
  }
  assert.deepEqual(
    serialize("windows", '{"theme":"custom","islands":true,"custom":{"workspace":"#112233"}}', "blue"),
    {
      format: "wanderer-transfer",
      version: 1,
      source: "1.5.0",
      platform: "windows",
      appearance: { theme: "custom", layout: "islands", logo: "blue" },
    },
  );
});

test("missing and wrong-typed fields are omitted, not guessed as chosen defaults", () => {
  for (const [appearance, logo] of [
    [null, null],
    [undefined, undefined],
    ["", ""],
    ["{}", "UNKNOWN"],
    ['{"theme":"future","islands":"true"}', "blue "],
    ['{"theme":null,"islands":null}', "constructor"],
    ['{"theme":{},"islands":0}', "__proto__"],
    ['[{"theme":"system"}]', null],
    [{ theme: "system", islands: false }, { id: "blue" }],
  ]) {
    assert.deepEqual(serializeAppearanceTransfer("linux", appearance, logo), {
      kind: "no-explicit-choices",
    });
  }
  assert.deepEqual(serialize("linux", '{"theme":"unknown","islands":false}', null).appearance, {
    layout: "joined",
  });
  assert.deepEqual(serialize("linux", '{"theme":"system"}', null).appearance, {
    theme: "system",
  });
  assert.deepEqual(serialize("linux", "{malformed", "blue").appearance, { logo: "blue" });
});

test("oversize equally means raw UTF-8 bytes, before decoding appearance", () => {
  const legacy = '{"theme":"dark"}';
  const allowed = legacy.padEnd(MAX_LEGACY_APPEARANCE_BYTES);
  assert.deepEqual(serialize("linux", allowed, null).appearance, { theme: "dark" });
  assert.deepEqual(serialize("linux", allowed + " ", "blue").appearance, { logo: "blue" });
  const multibyte = JSON.stringify({ theme: "dark", ignored: "é".repeat(2_500) });
  assert.ok(multibyte.length < MAX_LEGACY_APPEARANCE_BYTES);
  assert.deepEqual(serialize("linux", multibyte, "blue").appearance, { logo: "blue" });
});

test("ambiguous root keys are not accidentally treated as saved choices", () => {
  assert.deepEqual(
    serialize("linux", String.raw`{"theme":"dark","th\u0065me":"light","islands":true}`, "blue").appearance,
    { logo: "blue" },
  );
  assert.deepEqual(
    serialize("linux", '{"theme":"dark","ignored":{"theme":"light","islands":false},"islands":true}', null).appearance,
    { theme: "dark", layout: "islands" },
  );
  assert.deepEqual(
    serialize("linux", String.raw`{"unused":"} \"islands\": false","islands":true,"theme":"nord"}`, null).appearance,
    { theme: "nord", layout: "islands" },
  );
});

test("only the two exact native platform strings can describe the export", () => {
  for (const platform of ["Linux", "win32", "macos", "", null, new String("linux")]) {
    assert.deepEqual(serializeAppearanceTransfer(platform, '{"theme":"system"}', "blue"), {
      kind: "unsupported-platform",
    });
  }
});

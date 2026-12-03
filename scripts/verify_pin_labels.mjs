import assert from "node:assert/strict";
import { test } from "node:test";
import { unavailablePinLabel } from "../src/pathPlaces.ts";

test("unavailable POSIX pins preserve literal backslashes", () => {
  assert.equal(unavailablePinLabel("/home/fixture/Client\\Archive"), "Client\\Archive");
  assert.equal(unavailablePinLabel("/home/fixture/Client\\Archive/Reports"), "Reports");
  assert.equal(unavailablePinLabel("/"), "Missing folder");
});

test("unavailable Windows pins split drive, extended and UNC paths", () => {
  assert.equal(unavailablePinLabel("C:\\Users\\fixture\\Client Archive"), "Client Archive");
  assert.equal(unavailablePinLabel("C:/Users/fixture/Reports"), "Reports");
  assert.equal(unavailablePinLabel("\\\\?\\C:\\Users\\fixture\\Reports"), "Reports");
  assert.equal(unavailablePinLabel("\\\\server\\share\\Reports\\"), "Reports");
});

import { strict as assert } from "node:assert";
import test from "node:test";
import { activateTab, addTab, beginRead, closeTab, createWorkspace, finishRead } from "../src/tabNavigation.ts";

const get = (workspace, tabId) => workspace.tabs.find(tab => tab.id === tabId);
const read = (state, id, path) => {
  const [pending, token] = beginRead(state, id, { mode: "push", path });
  assert.ok(token);
  return finishRead(pending, token, { folder: { path } });
};

test("out-of-order folder reads stay in their own tabs and Back affects only A", () => {
  const first = read(createWorkspace(), 1, "/home");
  const [loadingA, tokenA] = beginRead(first, 1, { mode: "push", path: "/home/A" });
  const [loadingBoth, tokenB] = beginRead(addTab(loadingA), 2, { mode: "push", path: "/home/B" });
  const withB = finishRead(loadingBoth, tokenB, { folder: { path: "/home/B" } });
  const both = finishRead(withB, tokenA, { folder: { path: "/home/A" } });
  assert.equal(both.active, 2);
  assert.equal(get(both, 2), get(withB, 2));
  assert.equal(get(both, 1).folder.path, "/home/A");
  const [back, token] = beginRead(activateTab(both, 1), 1, { mode: "back" });
  assert.equal(token.target, "/home");
  const result = finishRead(back, token, { folder: { path: "/home" } });
  assert.equal(result.active, 1);
  assert.equal(get(result, 1).history.index, 0);
  assert.equal(get(result, 2).folder.path, "/home/B");
});

test("closing a pending tab permanently invalidates its read", () => {
  const [loading, token] = beginRead(addTab(createWorkspace()), 2, { mode: "push", path: "/home/A" });
  const closed = closeTab(loading, 2);
  const replacement = addTab(closed);
  assert.equal(closed.active, 1);
  assert.equal(replacement.active, 3);
  assert.equal(finishRead(replacement, token, { folder: { path: "/home/A" } }), replacement);
  assert.equal(finishRead(replacement, token, { error: "lost directory" }), replacement);
});

test("superseded reads and failed Back cannot replace the committed folder", () => {
  let state = read(read(createWorkspace(), 1, "/home"), 1, "/home/A");
  let old, current;
  [state, old] = beginRead(state, 1, { mode: "push", path: "/home/B" });
  [state, current] = beginRead(state, 1, { mode: "back" });
  assert.equal(finishRead(state, old, { folder: { path: "/home/B" } }), state);
  state = finishRead(state, current, { error: "unavailable" });
  assert.equal(get(state, 1).folder.path, "/home/A");
  assert.equal(get(state, 1).history.index, 1);
  assert.equal(get(state, 1).error, "unavailable");
});

test("pushing a new location after Back drops Forward and refresh preserves history", () => {
  let state = read(read(read(createWorkspace(), 1, "/home"), 1, "/home/A"), 1, "/home/B");
  let token;
  [state, token] = beginRead(state, 1, { mode: "back" });
  state = finishRead(state, token, { folder: { path: "/home/A" } });
  state = read(state, 1, "/home/C");
  [state, token] = beginRead(state, 1, { mode: "refresh", path: "/home/C" });
  state = finishRead(state, token, { folder: { path: "/home/C" } });
  assert.deepEqual(get(state, 1).history, { paths: ["/home", "/home/A", "/home/C"], index: 2 });
  assert.equal(beginRead(state, 1, { mode: "forward" })[1], null);
});

// Exercise the installed WebView2 with a synthetic HOME. Exit 2 only when the
// runner's WebView2 does not expose CDP; an attached app must pass the checks.
import fs from "node:fs";
import path from "node:path";

const home = process.argv[2];
const port = process.argv[3];
if (!home || !port) throw new Error("Expected synthetic home and CDP port");
const studio = path.join(home, "Studio");
const original = path.join(studio, "fictional élan.txt");
const collision = path.join(studio, "Existing.txt");
const renamed = path.join(studio, "revised élan.txt");
const moved = path.join(studio, "Archive", "revised élan.txt");
const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
async function waitFor(predicate, label, timeout = 15000) {
  const deadline = Date.now() + timeout;
  while (Date.now() < deadline) {
    if (await predicate()) return;
    await sleep(200);
  }
  throw new Error(`Timed out waiting for ${label}`);
}

let target;
try {
  await waitFor(async () => {
    try {
      const response = await fetch(`http://127.0.0.1:${port}/json/list`);
      if (!response.ok) return false;
      const pages = (await response.json()).filter(item => item.type === "page" && item.webSocketDebuggerUrl);
      target = pages.find(item => /tauri|wanderer/i.test(`${item.url} ${item.title}`));
      return Boolean(target);
    } catch { return false; }
  }, "WebView2 CDP target", 12000);
} catch {
  console.log("UNVERIFIED: installed WebView2 did not expose a CDP target on this runner");
  process.exit(2);
}

const socket = new WebSocket(target.webSocketDebuggerUrl);
const pending = new Map();
let sequence = 0;
socket.addEventListener("message", event => {
  const message = JSON.parse(event.data);
  if (!message.id || !pending.has(message.id)) return;
  const { resolve, reject } = pending.get(message.id);
  pending.delete(message.id);
  if (message.error) reject(new Error(message.error.message));
  else resolve(message.result);
});
try {
  await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("WebView2 CDP socket timed out")), 10000);
    socket.addEventListener("open", () => { clearTimeout(timer); resolve(); }, { once: true });
    socket.addEventListener("error", error => { clearTimeout(timer); reject(error); }, { once: true });
  });
} catch {
  console.log("UNVERIFIED: installed WebView2 rejected a CDP connection on this runner");
  process.exit(2);
}
function send(method, params) {
  return new Promise((resolve, reject) => {
    const id = ++sequence;
    const timer = setTimeout(() => {
      if (pending.delete(id)) reject(new Error(`CDP timed out: ${method}`));
    }, 15000);
    pending.set(id, {
      resolve: value => { clearTimeout(timer); resolve(value); },
      reject: error => { clearTimeout(timer); reject(error); },
    });
    socket.send(JSON.stringify({ id, method, params }));
  });
}
async function evaluate(expression) {
  const response = await send("Runtime.evaluate", {
    expression, returnByValue: true, awaitPromise: true,
  });
  if (response.exceptionDetails) throw new Error(response.exceptionDetails.text);
  return response.result.value;
}
const q = selector => `document.querySelector(${JSON.stringify(selector)})`;
async function click(selector) {
  if (!(await evaluate(`Boolean(${q(selector)})`))) throw new Error(`Missing control: ${selector}`);
  await evaluate(`${q(selector)}.click()`);
}
async function setInput(selector, value) {
  await evaluate(`(() => {
    const input = ${q(selector)};
    if (!input) throw new Error("Missing input: ${selector}");
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set.call(input, ${JSON.stringify(value)});
    input.dispatchEvent(new Event("input", { bubbles: true }));
  })()`);
}

try {
  await waitFor(() => evaluate(`Boolean(${q('.file-item[aria-label="Studio, Folder"]')})`), "Studio in installed app");
  await evaluate(`${q('.file-item[aria-label="Studio, Folder"]')}.dispatchEvent(new MouseEvent("dblclick", { bubbles: true, detail: 2 }))`);
  await waitFor(() => evaluate(`${q('h1')}?.textContent === "Studio"`), "Studio folder view");
  await click('.file-item[aria-label="fictional élan.txt, TXT file"]');
  await waitFor(() => evaluate(`Boolean(${q('.file-action-pair button:first-child')})`), "Rename button");
  if (await evaluate(`Boolean(${q('.trash-action')})`)) throw new Error("Windows Trash action was exposed");
  await click('.file-action-pair button:first-child');
  await setInput('.action-input', 'Existing.txt');
  await click('.action-submit');
  await waitFor(() => evaluate(`${q('.action-error')}?.textContent?.includes("already exists")`), "collision error");
  if (fs.readFileSync(original, "utf8") !== "synthetic installed-app fixture" || fs.readFileSync(collision, "utf8") !== "existing bytes") {
    throw new Error("Collision changed a synthetic payload");
  }
  await setInput('.action-input', 'revised élan.txt');
  await click('.action-submit');
  await waitFor(() => fs.existsSync(renamed), "renamed synthetic file");
  if (fs.readFileSync(renamed, "utf8") !== "synthetic installed-app fixture" || fs.existsSync(original)) {
    throw new Error("Rename did not preserve payload");
  }
  await waitFor(() => evaluate(`${q('.inspector h2')}?.textContent === "revised élan.txt"`), "selection after rename");
  await click('.file-action-pair button:last-child');
  await waitFor(() => evaluate(`${q('#action-title')}?.textContent === "Move file"`), "Move dialog");
  await click('.destination-row[data-folder-name="Archive"]');
  await waitFor(() => evaluate(`${q('.destination-path')}?.textContent?.endsWith("Archive")`), "Archive destination");
  await click('.action-submit');
  await waitFor(() => fs.existsSync(moved), "moved synthetic file");
  if (fs.readFileSync(moved, "utf8") !== "synthetic installed-app fixture" || fs.existsSync(renamed)) {
    throw new Error("Move did not preserve payload");
  }
  if (await evaluate(`${q('h1')}?.textContent`) !== "Studio") throw new Error("Move changed the viewed folder");
  console.log("PASS: installed Windows UI browsed synthetic home, rejected collision, renamed and moved UTF-8 named file, preserved bytes, and hid Trash");
} finally {
  socket.close();
}

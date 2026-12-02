// Exercise the installed Tauri WebView2 window through Microsoft's local CDP port.
// All folder contents are synthetic and created under the runner's ephemeral home.
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { mkdir, mkdtemp, rm, writeFile } from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';

const binary = process.argv[2];
if (!binary || !path.isAbsolute(binary)) throw new Error('Pass the absolute installed Wanderer.exe path');
const fixture = await mkdtemp(path.join(os.homedir(), 'WandererFixture-'));
const studio = path.join(fixture, 'Studio');
await mkdir(studio);
await writeFile(path.join(studio, 'notes élan & ideas.txt'), 'Synthetic Windows native fixture.\n');

const pause = ms => new Promise(resolve => setTimeout(resolve, ms));
async function waitFor(task, description, timeoutMs = 30000) {
  const deadline = Date.now() + timeoutMs;
  let lastError;
  while (Date.now() < deadline) {
    try {
      const value = await task();
      if (value) return value;
    } catch (error) { lastError = error; }
    await pause(200);
  }
  throw new Error(`Timed out waiting for ${description}: ${lastError || 'no matching state'}`);
}

async function connect(port) {
  const target = await waitFor(async () => {
    const response = await fetch(`http://127.0.0.1:${port}/json/list`);
    const targets = await response.json();
    return targets.find(item => item.type === 'page' && item.webSocketDebuggerUrl);
  }, `WebView2 debugging target on ${port}`);
  const socket = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((resolve, reject) => {
    socket.addEventListener('open', resolve, { once: true });
    socket.addEventListener('error', reject, { once: true });
  });
  let nextId = 0;
  const pending = new Map();
  socket.addEventListener('message', event => {
    const message = JSON.parse(event.data);
    if (!message.id || !pending.has(message.id)) return;
    const { resolve, reject, timer } = pending.get(message.id);
    pending.delete(message.id);
    clearTimeout(timer);
    if (message.error) reject(new Error(JSON.stringify(message.error)));
    else resolve(message.result);
  });
  function call(method, params = {}) {
    const id = ++nextId;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => { pending.delete(id); reject(new Error(`${method} timed out`)); }, 15000);
      pending.set(id, { resolve, reject, timer });
      socket.send(JSON.stringify({ id, method, params }));
    });
  }
  async function evaluate(expression) {
    const result = await call('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
    if (result.exceptionDetails) throw new Error(result.exceptionDetails.text);
    return result.result?.value;
  }
  return { socket, call, evaluate };
}

function launch(port) {
  return spawn(binary, [], {
    env: { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}` },
    stdio: 'ignore',
  });
}

function stop(child) {
  if (!child || child.exitCode !== null) return;
  try { execFileSync('taskkill', ['/PID', String(child.pid), '/T', '/F'], { stdio: 'ignore' }); }
  catch { child.kill(); }
}

async function inspect(port) {
  const client = await connect(port);
  await waitFor(() => client.evaluate('document.querySelector(".content-kicker")?.textContent === "LOCAL FILES"'), 'native local file canvas');
  return client;
}

let app;
let client;
try {
  app = launch(9222);
  client = await inspect(9222);
  console.log('Connected to the installed Wanderer WebView2 window');
  async function activateFile(name, doubleClick = false) {
    const expression = `(() => { const item = [...document.querySelectorAll('.file-item')].find(element => element.getAttribute('aria-label')?.startsWith(${JSON.stringify(name + ',')})); if (!item) return false; ${doubleClick ? "item.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));" : 'item.click();'} return true; })()`;
    return client.evaluate(expression);
  }
  await waitFor(() => activateFile(path.basename(fixture), true), 'synthetic folder in native home');
  await waitFor(() => client.evaluate(`document.querySelector('h1')?.textContent === ${JSON.stringify(path.basename(fixture))}`), 'synthetic fixture folder');
  await waitFor(() => activateFile('Studio', true), 'nested folder button');
  await waitFor(() => client.evaluate('document.querySelector("h1")?.textContent === "Studio"'), 'nested synthetic folder');
  await waitFor(() => activateFile('notes élan & ideas.txt'), 'synthetic file row');
  await waitFor(() => client.evaluate('document.querySelector(".inspector h2")?.textContent === "notes élan & ideas.txt"'), 'native details selection');
  console.log('PASS: installed app browsed a synthetic folder and selected a non-ASCII filename');

  await client.evaluate('document.querySelector(".settings-button").click()');
  await waitFor(() => client.evaluate('document.querySelector(".settings-header h2")?.textContent === "Appearance"'), 'Appearance settings');
  await client.evaluate('document.querySelector(".theme-option:nth-child(5)").click()');
  await client.evaluate('document.querySelector(".islands-setting").click()');
  await waitFor(() => client.evaluate('document.querySelector(".app-shell")?.dataset.theme === "lagoon" && document.querySelector(".app-shell")?.dataset.islands === "true"'), 'live Appearance change');
  await client.evaluate('document.querySelector(".settings-header .icon-button").click()');
  assert.equal(await client.evaluate('document.querySelector(".inspector h2")?.textContent'), 'notes élan & ideas.txt');
  console.log('PASS: installed app changed Appearance without losing selection');
  client.socket.close();
  stop(app);
  await pause(1000);

  app = launch(9223);
  client = await inspect(9223);
  await waitFor(() => client.evaluate('document.querySelector(".app-shell")?.dataset.theme === "lagoon" && document.querySelector(".app-shell")?.dataset.islands === "true"'), 'Appearance after native relaunch');
  console.log('PASS: Appearance persisted across installed app relaunch');
} finally {
  client?.socket.close();
  stop(app);
  await rm(fixture, { recursive: true, force: true });
}

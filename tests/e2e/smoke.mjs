#!/usr/bin/env node
// Headless Tauri WebDriver smoke test for the local Settings window.
// Zero dependencies: speaks W3C WebDriver to tauri-driver over HTTP.
//
// Runs under xvfb-run (see .github/workflows/e2e.yml). The app boots with
// WHATRUST_E2E=settings, which creates the Settings webview first so
// WebKitWebDriver's automation session attaches to it instead of the remote
// WhatsApp Web page.

import { spawn } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..");
const app = process.env.WHATRUST_BIN || path.join(root, "src-tauri", "target", "debug", "whatrust");
const driver =
  process.env.TAURI_DRIVER ||
  path.join(process.env.CARGO_HOME || path.join(os.homedir(), ".cargo"), "bin", "tauri-driver");
const base = process.env.WEBDRIVER_URL || "http://127.0.0.1:4444";

const tempRoot =
  !process.env.XDG_DATA_HOME || !process.env.XDG_CONFIG_HOME
    ? mkdtempSync(path.join(os.tmpdir(), "whatrust-e2e-"))
    : null;
const dataHome = process.env.XDG_DATA_HOME || path.join(tempRoot, "data");
const configHome = process.env.XDG_CONFIG_HOME || path.join(tempRoot, "config");

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let sessionId = null;
let driverProc = null;
let driverExit = null;

async function http(method, route, body, timeoutMs = 30000) {
  const res = await fetch(base + route, {
    method,
    headers: body === undefined ? undefined : { "content-type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
    signal: AbortSignal.timeout(timeoutMs),
  });
  const text = await res.text();
  let payload;
  try {
    payload = text ? JSON.parse(text) : {};
  } catch {
    throw new Error(`${method} ${route}: non-JSON response (${res.status}): ${text}`);
  }
  if (!res.ok) {
    const value = payload.value ?? payload;
    throw new Error(
      `${method} ${route}: ${res.status} ${value.error || ""}${value.message ? `: ${value.message}` : ""}`.trim(),
    );
  }
  return payload.value;
}

async function waitForDriver() {
  const deadline = Date.now() + 30000;
  let last;
  while (Date.now() < deadline) {
    if (driverExit !== null) throw new Error(`tauri-driver exited early with code ${driverExit}`);
    try {
      const res = await fetch(`${base}/status`, { signal: AbortSignal.timeout(2000) });
      if (res.ok) return;
      last = `status ${res.status}`;
    } catch (e) {
      last = e.message;
    }
    await sleep(200);
  }
  throw new Error(`tauri-driver did not answer on ${base}: ${last}`);
}

async function exec(script) {
  return http("POST", `/session/${sessionId}/execute/sync`, { script, args: [] }, 20000);
}

async function waitFor(script, description, timeoutMs = 30000) {
  const deadline = Date.now() + timeoutMs;
  let last;
  while (Date.now() < deadline) {
    try {
      const value = await exec(script);
      if (value) return value;
      last = "not ready";
    } catch (e) {
      last = e.message;
    }
    await sleep(250);
  }
  throw new Error(`timed out waiting for ${description}: ${last}`);
}

let ipcCounter = 0;
async function invoke(command, args = {}) {
  const key = `__whatrustE2E${++ipcCounter}`;
  await exec(`
    window[${JSON.stringify(key)}] = { pending: true };
    window.__TAURI__.core.invoke(${JSON.stringify(command)}, ${JSON.stringify(args)}).then(
      (value) => { window[${JSON.stringify(key)}] = { pending: false, ok: true, value }; },
      (error) => { window[${JSON.stringify(key)}] = { pending: false, ok: false, error: String(error) }; }
    );
    return true;
  `);
  const result = await waitFor(
    `const r = window[${JSON.stringify(key)}];
     return r && !r.pending ? r : null;`,
    `${command} IPC`,
  );
  if (!result.ok) throw new Error(`${command} rejected: ${result.error}`);
  return result.value;
}

const checks = [];
function check(name, condition, detail = "") {
  if (!condition) throw new Error(`${name}${detail ? `: ${detail}` : ""}`);
  checks.push(name);
  console.log(`ok - ${name}${detail ? ` (${detail})` : ""}`);
}

function appLog() {
  const logFile = path.join(dataHome, "whatRust", "logs", "whatrust.log");
  return existsSync(logFile) ? readFileSync(logFile, "utf8") : "(no app log)";
}

async function run() {
  if (!existsSync(app)) throw new Error(`app binary not found: ${app}`);
  if (!existsSync(driver)) throw new Error(`tauri-driver not found: ${driver}`);

  driverProc = spawn(driver, [], {
    env: {
      ...process.env,
      WHATRUST_E2E: "settings",
      XDG_DATA_HOME: dataHome,
      XDG_CONFIG_HOME: configHome,
    },
    stdio: ["ignore", "pipe", "pipe"],
  });
  driverProc.stdout.on("data", (d) => process.stdout.write(`[tauri-driver] ${d}`));
  driverProc.stderr.on("data", (d) => process.stderr.write(`[tauri-driver] ${d}`));
  driverProc.on("exit", (code) => {
    driverExit = code ?? 1;
  });

  await waitForDriver();

  const session = await http(
    "POST",
    "/session",
    {
      capabilities: {
        alwaysMatch: {
          browserName: "wry",
          "tauri:options": { application: app, args: [] },
        },
      },
    },
    120000,
  );
  sessionId = session.sessionId;
  check("webdriver session created", Boolean(sessionId), sessionId);

  await waitFor(
    "return document.readyState === 'complete' && !!document.body && !!window.__TAURI__;",
    "settings document to boot",
    60000,
  );
  check("window boot", true, await exec("return document.title;"));

  const url = await exec("return location.href;");
  check("local settings origin", !url.startsWith("https://web.whatsapp.com"), url);

  const sections = await exec("return document.querySelectorAll('section.group').length;");
  check("settings sections rendered", sections >= 7, `${sections} sections`);

  const navLinks = await exec("return document.querySelectorAll('.settings-nav a').length;");
  check("settings navigation rendered", navLinks >= 8, `${navLinks} links`);

  const prefsVisible = await exec(`
    const prefs = document.querySelector('.prefs');
    if (!prefs) return false;
    const r = prefs.getBoundingClientRect();
    return r.width > 0 && r.height > 0;
  `);
  check("settings content visible", prefsVisible === true);

  await exec(`
    window.__e2eAlert = 'open';
    window.Dlg.alert('Verificação E2E', { title: 'whatRust E2E' }).then(() => { window.__e2eAlert = 'closed'; });
    return true;
  `);
  const modal = await waitFor(
    `const box = document.querySelector('.dlg');
     if (!box) return null;
     const r = box.getBoundingClientRect();
     return { role: box.getAttribute('role'), modal: box.getAttribute('aria-modal'), width: r.width, height: r.height, backdrop: !!document.querySelector('.dlg-backdrop') };`,
    "settings modal to render",
  );
  check(
    "settings modal rendered",
    modal.role === "dialog" &&
      modal.modal === "true" &&
      modal.backdrop &&
      modal.width > 0 &&
      modal.height > 0,
    JSON.stringify(modal),
  );
  await exec("document.querySelector('.dlg .dlg-actions button')?.click(); return true;");
  await waitFor("return window.__e2eAlert === 'closed';", "modal to close");

  const settings = await invoke("get_settings");
  check(
    "get_settings IPC",
    settings &&
      typeof settings.language === "string" &&
      typeof settings.notifications === "boolean",
    `language=${settings?.language}`,
  );

  const accounts = await invoke("list_accounts");
  check(
    "list_accounts IPC",
    Array.isArray(accounts) && accounts.length >= 1,
    `${accounts?.length} account(s)`,
  );

  const lock = await invoke("get_lock_status");
  check("get_lock_status IPC", lock && typeof lock === "object");

  const roundTrip = await invoke("set_settings", { settings });
  check("set_settings IPC round-trip", roundTrip === null || typeof roundTrip === "object");
  const after = await invoke("get_settings");
  check(
    "settings stable after save",
    after.language === settings.language && after.notifications === settings.notifications,
  );

  console.log(`\n${checks.length} WebDriver smoke checks passed.`);
}

run()
  .catch((e) => {
    console.error(`\nFAIL: ${e.stack || e.message}`);
    console.error("\n--- app log ---\n" + appLog());
    process.exitCode = 1;
  })
  .finally(async () => {
    if (sessionId) {
      try {
        await http("DELETE", `/session/${sessionId}`, undefined, 10000);
      } catch {}
    }
    if (driverProc && driverExit === null) {
      driverProc.kill("SIGTERM");
      await sleep(300);
      if (driverExit === null) driverProc.kill("SIGKILL");
    }
    if (tempRoot) {
      try {
        rmSync(tempRoot, { recursive: true, force: true });
      } catch {}
    }
  });

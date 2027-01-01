// Pictures of every state of the settings window, to compare a design before and after.
//   npx vite --config scripts/manual-shots/vite.config.ts      (in another terminal)
//   node scripts/manual-shots/shoot-settings.mjs <output folder> [scene name part] [--light|--contrast]
// Sample data only (main.tsx); the browser is Edge, the engine the app's window uses too.
import { spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const [out, only = ""] = process.argv.slice(2).filter((arg) => !arg.startsWith("--"));
const scheme = process.argv.includes("--light") ? "light" : "dark";
const contrast = process.argv.includes("--contrast");
const WIDTH = Number(process.env.SHOT_WIDTH ?? 640);
const HEIGHT = 1000;
const SCALE = Number(process.env.SHOT_SCALE ?? 1.5); // 2 for the manual (manual/images).
const PORT = Number(process.env.SHOT_PORT ?? 9333); // Another one for each run at the same time.
const press = (text) => `[...document.querySelectorAll("button")].find((b) => b.textContent.includes(${JSON.stringify(text)}))?.click()`;
const openHelp = `document.querySelectorAll(".help-toggle").forEach((b, i) => { if (i < 3) b.click(); })`;
const openDetails = `document.querySelectorAll("details").forEach((d) => { d.open = true; })`;
// Name, query, what to do once drawn. Each is saved as the window (1000 px high) and in full.
const scenes = [
  ["01-basic", "tab=basic"],
  ["02-basic-unsaved", "tab=basic", `document.querySelector('.page input[type="checkbox"]:not(:disabled)').click()`],
  ["03-basic-help-open", "tab=basic", openHelp],
  ["04-basic-first-run", "tab=basic&scene=fresh"],
  ["05-basic-switch-asked", "tab=basic", `document.querySelector('[role="radio"][aria-checked="false"], input[type="radio"]:not(:checked)').click()`],
  ["06-basic-cloud", "tab=basic&mode=cloud&keys=1"],
  ["07-polish-local", "tab=polish&scene=polish"],
  ["08-polish-openai", "tab=polish&scene=polish&provider=openai&keys=1"],
  ["09-polish-off", "tab=polish"],
  ["10-dictionary", "tab=dictionary&offer=1"],
  ["10b-dictionary-condition", "tab=dictionary&offer=1", `document.querySelectorAll(".dictionary-suggestions li")[1].querySelector("button").click(); setTimeout(() => [...document.querySelectorAll(".row-actions button")].filter((b) => b.textContent === "編集").at(-1).click(), 100)`],
  ["11-setup", "tab=setup"],
  ["12-setup-first-run", "tab=setup&scene=fresh"],
  ["13-diagnostics", "tab=diagnostics&data=1"],
  ["14-diagnostics-open", "tab=diagnostics&data=1", openDetails],
  ["15-update-notice", "tab=basic&newer=9.9.9"],
];

mkdirSync(out, { recursive: true });
const edge = spawn("C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe", ["--headless=new", "--disable-gpu",
  `--remote-debugging-port=${PORT}`, "--hide-scrollbars", `--user-data-dir=${mkdtempSync(join(tmpdir(), "vw-shots-"))}`, "about:blank"], { stdio: "ignore" });
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
let target;
for (let i = 0; i < 50 && !target; i += 1) {
  await sleep(200);
  target = await fetch(`http://127.0.0.1:${PORT}/json`).then((r) => r.json()).then((l) => l.find((t) => t.type === "page")).catch(() => undefined);
}
const socket = new WebSocket(target.webSocketDebuggerUrl);
await new Promise((done) => { socket.onopen = done; });
let id = 0;
const waiting = new Map();
const problems = [];
socket.onmessage = ({ data }) => {
  const message = JSON.parse(data);
  if (message.id) waiting.get(message.id)?.(message.result ?? message.error);
  else if (message.method === "Runtime.exceptionThrown") problems.push(message.params.exceptionDetails.exception?.description ?? "exception");
  else if (message.method === "Runtime.consoleAPICalled" && message.params.type === "error") problems.push(message.params.args.map((a) => a.value ?? a.description).join(" ").slice(0, 200));
};
const send = (method, params = {}) => new Promise((done) => { id += 1; waiting.set(id, done); socket.send(JSON.stringify({ id, method, params })); });
const run = async (expression) => (await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true })).result?.value;
const size = (height) => send("Emulation.setDeviceMetricsOverride", { width: WIDTH, height, deviceScaleFactor: SCALE, mobile: false });
const save = async (name) => writeFileSync(join(out, `${name}.png`), Buffer.from((await send("Page.captureScreenshot", { format: "png" })).data, "base64"));
await send("Page.enable");
await send("Runtime.enable");
await send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: scheme },
  { name: "prefers-reduced-motion", value: "reduce" }, ...(contrast ? [{ name: "forced-colors", value: "active" }] : [])] });
for (const [name, query, act] of scenes.filter(([name]) => name.includes(only))) {
  await size(HEIGHT);
  await send("Page.navigate", { url: `http://localhost:1430/scripts/manual-shots/index.html?${query}` });
  // Drawn, on the asked tab, with the sample answers in.
  const tab = new URLSearchParams(query).get("tab");
  let drawn = false;
  for (let i = 0; i < 40 && !drawn; i += 1) {
    await sleep(150);
    drawn = await run(`location.search === ${JSON.stringify(`?${query}`)} && document.getElementById("page-${tab}")?.childElementCount > 0`);
  }
  // One page that does not draw means the others will not either: say why and stop.
  if (!drawn) { problems.push(`${name}: not drawn`); break; }
  await sleep(400);
  if (act) { await run(act); await sleep(300); }
  await save(name);
  // As tall as everything it holds.
  const more = await run(`(() => { const p = document.querySelector(".page"); return p ? p.scrollHeight - p.clientHeight : 0; })()`);
  if (more > 0) { await size(HEIGHT + more + 2); await sleep(250); await save(`${name}-full`); }
  const wide = await run(`document.documentElement.scrollWidth > innerWidth || [...document.querySelectorAll(".page")].some((p) => p.scrollWidth > p.clientWidth + 1)`);
  console.log(name, more > 0 ? `full ${HEIGHT + more}px` : "fits", wide ? "WIDER THAN THE WINDOW" : "");
}
if (problems.length) console.log("problems:", [...new Set(problems)]);
edge.kill();
process.exit(0);

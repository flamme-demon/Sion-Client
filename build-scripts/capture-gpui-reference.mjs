// Render only the existing Tauri React components, in a disposable Chromium
// profile, for comparison with GPUI. Never opens a Matrix session.
import { spawn } from "node:child_process";
import { mkdtemp, mkdir, writeFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { once } from "node:events";
const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const destination = resolve(root, "sion-gpui/artifacts/reference");
await mkdir(destination, { recursive: true });
const profile = await mkdtemp(`${tmpdir()}/sion-reference-`);
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let browser, server, socket;
let browserLog = "", serverLog = "";
try {
  server = spawn("nice", ["-n", "15", "node", "node_modules/vite/bin/vite.js", "--host", "127.0.0.1", "--port", "5187"], { cwd: root, stdio: ["ignore", "pipe", "pipe"] });
  for (const stream of [server.stdout, server.stderr]) stream.on("data", (bytes) => { serverLog += bytes; });
  let ready = false;
  for (let i = 0; i < 100; i++) {
    try { if ((await fetch("http://127.0.0.1:5187/build-scripts/gpui-reference/index.html")).ok) { ready = true; break; } } catch {}
    await sleep(100);
  }
  if (!ready) throw Error(`Serveur de référence indisponible : ${serverLog}`);
  browser = spawn("nice", ["-n", "15", "chromium", "--headless=new", "--no-sandbox", "--disable-gpu", "--disable-dev-shm-usage", "--disable-background-networking", "--no-first-run", "--no-default-browser-check", "--renderer-process-limit=2", `--user-data-dir=${profile}`, "--remote-debugging-port=0", "about:blank"], { stdio: ["ignore", "ignore", "pipe"] });
  browser.stderr.on("data", (bytes) => { browserLog += bytes; });
  for (let i = 0; i < 100 && !browserLog.includes("DevTools listening on"); i++) await sleep(100);
  const endpoint = browserLog.match(/DevTools listening on (ws:\/\/[^\s]+)/)?.[1];
  if (!endpoint) throw Error(`Chromium indisponible : ${browserLog.slice(-2000)}`);
  socket = new WebSocket(endpoint); await once(socket, "open");
  let counter = 0; const pending = new Map(); const errors = [];
  const command = (method, params = {}, sessionId) => new Promise((resolve, reject) => {
    const id = ++counter; pending.set(id, { resolve, reject }); socket.send(JSON.stringify({ id, method, params, sessionId }));
  });
  socket.addEventListener("message", ({ data }) => {
    const message = JSON.parse(String(data));
    if (message.id) {
      const promise = pending.get(message.id); pending.delete(message.id);
      if (message.error) promise?.reject(Error(JSON.stringify(message.error))); else promise?.resolve(message.result);
    } else if (message.method === "Fetch.requestPaused") {
      const { requestId, request } = message.params;
      const allowed = /^(http:\/\/127\.0\.0\.1:5187\/|data:|blob:)/.test(request.url);
      void command(allowed ? "Fetch.continueRequest" : "Fetch.failRequest", allowed ? { requestId } : { requestId, errorReason: "BlockedByClient" }, message.sessionId);
    } else if (message.method === "Runtime.exceptionThrown") errors.push(message.params.exceptionDetails);
  });
  const { targetId } = await command("Target.createTarget", { url: "about:blank" });
  const { sessionId } = await command("Target.attachToTarget", { targetId, flatten: true });
  const page = (method, params) => command(method, params, sessionId);
  await page("Page.enable"); await page("Runtime.enable");
  await page("Emulation.setEmulatedMedia", {features:[{name:"hover",value:"hover"},{name:"pointer",value:"fine"}]});
  await page("Fetch.enable", { patterns: [{ urlPattern: "*" }] });
  await page("Emulation.setDeviceMetricsOverride", { width: 1440, height: 900, deviceScaleFactor: 1, mobile: false });
  for (const scenario of (process.argv.slice(2).length ? process.argv.slice(2) : ["shell"])) {
    errors.length = 0;
    await page("Page.navigate", { url: `http://127.0.0.1:5187/build-scripts/gpui-reference/index.html?scenario=${encodeURIComponent(scenario)}` });
    let loaded = false;
    for (let i = 0; i < 200; i++) {
      await sleep(100);
      const { result } = await page("Runtime.evaluate", { expression: "JSON.stringify({ready:window.__SION_REFERENCE_READY__,error:window.__SION_REFERENCE_ERROR__})", returnByValue: true });
      if (result.value) {
        const status = JSON.parse(result.value);
        if (status.error) throw Error(status.error);
        if (status.ready) { loaded = true; break; }
      }
    }
    if (!loaded) throw Error(`Référence non chargée : ${JSON.stringify(errors).slice(0,3000)}`);
    await sleep(1500);
    if (errors.length) throw Error(JSON.stringify(errors).slice(0,3000));
    const { data } = await page("Page.captureScreenshot", { format: "png" });
    await writeFile(resolve(destination, `${scenario}.png`), Buffer.from(data, "base64"));
    const { result } = await page("Runtime.evaluate", { expression: `JSON.stringify(Object.fromEntries(Object.entries({workspace:'.app-root',main:'.sion-main-area',chat:'.sion-conversation',channels:'[data-module-salons]',profile:'.sion-carte-profil',header:'.sion-chat-header',espaces:'.sion-barre-espaces'}).map(([key,selector])=>{const e=document.querySelector(selector),r=e?.getBoundingClientRect();return[key,r?[r.x,r.y,r.width,r.height]:null]})))`, returnByValue: true });
    const geometry=JSON.parse(result.value);
    const extra=await page("Runtime.evaluate",{expression:`JSON.stringify({bubbles:Object.fromEntries([...document.querySelectorAll('.sion-message-bulle')].map(e=>{const r=e.getBoundingClientRect();return ['bubble-'+e.closest('[data-event-id]')?.getAttribute('data-event-id')?.replace('$',''),[r.x,r.y,r.width,r.height]]})),composer:(()=>{const e=document.querySelector('.sion-saisie-actions')?.parentElement?.parentElement;if(!e)return null;const r=e.getBoundingClientRect();return[r.x,r.y,r.width,r.height]})()})`,returnByValue:true});
    const extras=JSON.parse(extra.result.value);Object.assign(geometry,extras.bubbles,{composer:extras.composer});
    const details=await page("Runtime.evaluate",{expression:`JSON.stringify([...document.querySelectorAll('.sion-saisie-ligne,.sion-saisie-champ,.sion-saisie-actions,.sion-saisie-actions>button,.sion-message-bulle p,.md-code-block,.sion-messages')].map(e=>{const r=e.getBoundingClientRect(),s=getComputedStyle(e);return{tag:e.tagName,class:e.className,text:e.textContent?.slice(0,35),rect:[r.x,r.y,r.width,r.height],font:s.fontFamily,size:s.fontSize,line:s.lineHeight,padding:s.padding,margin:s.margin,scrollTop:e.scrollTop,scrollHeight:e.scrollHeight}}))`,returnByValue:true});
    await writeFile(resolve(destination,`${scenario}.details.json`),JSON.stringify(JSON.parse(details.result.value),null,2)+"\n");
    await writeFile(resolve(destination, `${scenario}.json`), `${JSON.stringify(geometry, null, 2)}\n`);
    console.log(`OK référence Tauri ${scenario} : ${destination}/${scenario}.png`);
  }
} finally {
  socket?.close();
  for (const child of [browser, server]) if (child && child.exitCode === null) { child.kill("SIGTERM"); await Promise.race([once(child, "exit"), sleep(3000)]); if (child.exitCode === null) child.kill("SIGKILL"); }
  await writeFile(resolve(destination, "reference.log"), `${serverLog}\n${browserLog}`);
  await rm(profile, { recursive: true, force: true });
}

const assert = require("node:assert/strict");
const cp = require("node:child_process");
const fs = require("node:fs");
const http = require("node:http");
const net = require("node:net");
const os = require("node:os");
const path = require("node:path");
const { test } = require("node:test");
const vm = require("node:vm");

const REPO_ROOT = path.resolve(__dirname, "..");
const TRACKER_BIN = path.join(REPO_ROOT, "bin", "tracker.js");
const DASHBOARD_DIST_INDEX = path.join(REPO_ROOT, "dashboard", "dist", "index.html");
const CHROME_BIN = process.env.CHROME_PATH || "/usr/bin/google-chrome";

function closeServer(server) {
  return new Promise((resolve) => {
    try {
      server.closeAllConnections?.();
      server.close(() => resolve());
    } catch {
      resolve();
    }
  });
}

async function getFreePort() {
  const server = http.createServer();
  await new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(0, "127.0.0.1", resolve);
  });
  const port = server.address().port;
  await closeServer(server);
  return port;
}

function sendRawHttp(port, rawRequest) {
  return new Promise((resolve, reject) => {
    const socket = net.connect({ host: "127.0.0.1", port }, () => {
      socket.end(rawRequest);
    });
    const chunks = [];
    socket.on("data", (chunk) => chunks.push(chunk));
    socket.on("end", () => resolve(Buffer.concat(chunks).toString("utf8")));
    socket.on("error", reject);
  });
}

function parseRawHttpResponse(raw) {
  const sepIdx = raw.indexOf("\r\n\r\n");
  const head = sepIdx >= 0 ? raw.slice(0, sepIdx) : raw;
  let body = sepIdx >= 0 ? raw.slice(sepIdx + 4) : "";
  if (/transfer-encoding:\s*chunked/i.test(head)) {
    let decoded = "";
    let rest = body;
    while (rest.length > 0) {
      const lineEnd = rest.indexOf("\r\n");
      if (lineEnd < 0) break;
      const sizeHex = rest.slice(0, lineEnd).split(";")[0].trim();
      const size = parseInt(sizeHex, 16);
      if (!Number.isFinite(size) || size === 0) break;
      const start = lineEnd + 2;
      decoded += rest.slice(start, start + size);
      rest = rest.slice(start + size + 2);
    }
    body = decoded;
  }
  return { head, body };
}

function getNonLoopbackIPv4Addresses() {
  const addrs = [];
  const ifaces = os.networkInterfaces();
  for (const entries of Object.values(ifaces)) {
    for (const entry of entries || []) {
      if (entry.family === "IPv4" && !entry.internal && entry.address !== "127.0.0.1") {
        addrs.push(entry.address);
      }
    }
  }
  return addrs;
}

function canConnectTcp(host, port) {
  return new Promise((resolve) => {
    const socket = net.connect({ host, port });
    const done = (ok) => {
      socket.destroy();
      resolve(ok);
    };
    socket.setTimeout(1000);
    socket.once("connect", () => done(true));
    socket.once("timeout", () => done(false));
    socket.once("error", () => done(false));
  });
}

function listListeningAddrsForPort(port) {
  try {
    const out = cp.execFileSync("lsof", ["-nP", "-i", `tcp:${port}`, "-sTCP:LISTEN"], {
      encoding: "utf8",
      timeout: 5000,
    });
    return out;
  } catch {
    return null;
  }
}

async function startMockAuthUpstream(t) {
  const upstream = http.createServer((req, res) => {
    if (req.url === "/api/auth/sign-in" && req.method === "POST") {
      res.writeHead(200, {
        "Content-Type": "application/json",
        "Set-Cookie": "insforge_refresh_token=e2e-refresh-tok; Domain=.insforge.app; Path=/; HttpOnly; SameSite=Lax",
      });
      res.end(JSON.stringify({ accessToken: "e2e-access", user: { id: "u-e2e" } }));
      return;
    }
    res.writeHead(200, { "Content-Type": "application/json" });
    res.end(JSON.stringify({ ok: true }));
  });
  await new Promise((resolve) => upstream.listen(0, "127.0.0.1", resolve));
  t.after(() => closeServer(upstream));
  return `http://127.0.0.1:${upstream.address().port}`;
}

async function startIsolatedServe(t, { extraArgs = [], upstreamBase = null } = {}) {
  const home = fs.mkdtempSync(path.join(os.tmpdir(), "tt-e2e-proxy-home-"));
  let child;
  t.after(async () => {
    // The server installs helpers under this home during initialization.
    // Wait until it closes before removing the tree, especially on Windows.
    if (child?.pid && child.exitCode === null && child.signalCode === null) {
      const closed = new Promise(resolve => child.once("close", resolve));
      child.kill("SIGKILL");
      await closed;
    }
    await fs.promises.rm(home, { recursive: true, force: true, maxRetries: 5, retryDelay: 100 });
  });

  const trackerDir = path.join(home, ".tokentracker", "tracker");
  fs.mkdirSync(trackerDir, { recursive: true });
  fs.writeFileSync(path.join(trackerDir, "cursors.json"), "{}\n");
  const cfg = {
    proxy: { mode: "off" },
    telemetry: false,
    ...(upstreamBase
      ? {
          baseUrl: upstreamBase,
          anonKey: "anon_" + "a".repeat(40),
          dashboardUrl: upstreamBase,
        }
      : {}),
  };
  fs.writeFileSync(path.join(trackerDir, "config.json"), JSON.stringify(cfg));

  const port = await getFreePort();
  const env = {
    ...process.env,
    HOME: home,
    USERPROFILE: home,
    APPDATA: path.join(home, "AppData", "Roaming"),
    LOCALAPPDATA: path.join(home, "AppData", "Local"),
    TOKENTRACKER_SKIP_LOCAL_RUNTIME_COPY: "1",
    TOKENTRACKER_PROXY_ENV_APPLIED: "1",
  };
  delete env.TOKENTRACKER_LOCAL_HOSTS;

  child = cp.spawn(
    process.execPath,
    [TRACKER_BIN, "serve", "--no-open", "--no-sync", "--no-replace", "--port", String(port), ...extraArgs],
    { env, stdio: ["ignore", "pipe", "pipe"] },
  );

  let stdout = "";
  let stderr = "";
  child.stdout.on("data", (chunk) => { stdout += String(chunk); });
  child.stderr.on("data", (chunk) => { stderr += String(chunk); });

  const deadline = Date.now() + 15000;
  let healthy = false;
  while (Date.now() < deadline) {
    if (child.exitCode !== null) {
      throw new Error(`serve exited early (${child.exitCode}): ${stderr}`);
    }
    try {
      const res = await fetch(`http://127.0.0.1:${port}/api/local-auth`);
      if (res.ok) {
        healthy = true;
        break;
      }
    } catch {
      // retry until healthy
    }
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  assert.ok(healthy, `serve did not become healthy on 127.0.0.1:${port}: ${stderr}`);

  return {
    port,
    home,
    child,
    getStdout: () => stdout,
    getStderr: () => stderr,
  };
}

async function startLoopbackProxy(t, targetPort) {
  const proxy = http.createServer((req, res) => {
    const upstreamReq = http.request(
      {
        hostname: "127.0.0.1",
        port: targetPort,
        path: req.url,
        method: req.method,
        headers: req.headers,
      },
      (upstreamRes) => {
        res.writeHead(upstreamRes.statusCode || 502, upstreamRes.headers);
        upstreamRes.pipe(res);
      },
    );
    upstreamReq.on("error", (err) => {
      if (!res.headersSent) {
        res.writeHead(502, { "Content-Type": "application/json" });
        res.end(JSON.stringify({ error: err.message }));
      } else {
        res.destroy();
      }
    });
    res.on("close", () => {
      if (!upstreamReq.destroyed) upstreamReq.destroy();
    });
    req.pipe(upstreamReq);
  });
  await new Promise((resolve) => proxy.listen(0, "127.0.0.1", resolve));
  t.after(() => closeServer(proxy));
  return proxy.address().port;
}

function proxyRequest(proxyPort, { method = "GET", path: reqPath = "/", headers = {}, body = null } = {}) {
  return new Promise((resolve, reject) => {
    const req = http.request(
      {
        hostname: "127.0.0.1",
        port: proxyPort,
        path: reqPath,
        method,
        headers,
      },
      (res) => {
        const chunks = [];
        res.on("data", (chunk) => chunks.push(chunk));
        res.on("end", () => {
          resolve({
            status: res.statusCode,
            headers: res.headers,
            body: Buffer.concat(chunks).toString("utf8"),
          });
        });
      },
    );
    req.on("error", reject);
    if (body != null) req.write(body);
    req.end();
  });
}

async function renderPageWithHeadlessChrome(targetUrl) {
  const userDataDir = fs.mkdtempSync(path.join(os.tmpdir(), "tt-e2e-chrome-"));
  const env = { ...process.env };
  delete env.http_proxy;
  delete env.https_proxy;
  delete env.HTTP_PROXY;
  delete env.HTTPS_PROXY;

  const chrome = cp.spawn(
    CHROME_BIN,
    [
      "--headless=new",
      "--no-sandbox",
      "--disable-gpu",
      "--disable-dev-shm-usage",
      "--disable-background-networking",
      "--no-first-run",
      "--no-proxy-server",
      `--user-data-dir=${userDataDir}`,
      "--remote-debugging-port=0",
      "--host-resolver-rules=MAP tokentracker.localhost 127.0.0.1, MAP tokentracker.local 127.0.0.1, MAP tokentracker.lan 127.0.0.1",
      "about:blank",
    ],
    { env, stdio: ["ignore", "pipe", "pipe"], detached: process.platform !== "win32" },
  );

  let ws = null;
  try {
    const wsUrl = await new Promise((resolve, reject) => {
      // Cold starts on a shared runner can exceed 10 s. Allow a bounded
      // startup budget, but report a real browser exit immediately.
      const timer = setTimeout(() => reject(new Error("Chrome DevTools did not start in time")), 30000);
      chrome.once("exit", (code, signal) => {
        clearTimeout(timer);
        reject(new Error("Chrome exited before DevTools was ready: " + (signal || code)));
      });
      let stderr = "";
      chrome.once("error", (err) => {
        clearTimeout(timer);
        reject(err);
      });
      chrome.stderr.on("data", (chunk) => {
        stderr += String(chunk);
        const match = stderr.match(/DevTools listening on (ws:\/\/[^\s]+)/);
        if (match) {
          clearTimeout(timer);
          resolve(match[1]);
        }
      });
    });

    const cdpPort = wsUrl.match(/:(\d+)\//)[1];
    const targets = await (await fetch(`http://127.0.0.1:${cdpPort}/json`)).json();
    const pageTarget = targets.find((entry) => entry.type === "page");
    assert.ok(pageTarget?.webSocketDebuggerUrl, "expected CDP page target");

    ws = new WebSocket(pageTarget.webSocketDebuggerUrl);
    await new Promise((resolve, reject) => {
      ws.addEventListener("open", resolve, { once: true });
      ws.addEventListener("error", reject, { once: true });
    });

    let msgId = 0;
    const send = (method, params = {}) =>
      new Promise((resolve, reject) => {
        const id = ++msgId;
        const cleanup = () => {
          clearTimeout(timer);
          ws.removeEventListener("message", onMessage);
          ws.removeEventListener("close", onClose);
        };
        const onClose = () => {
          cleanup();
          reject(new Error(`Chrome disconnected during ${method}`));
        };
        const timer = setTimeout(() => {
          cleanup();
          reject(new Error(`Chrome timed out during ${method} on ${new URL(targetUrl).hostname}`));
        }, 10000);
        const onMessage = (event) => {
          const payload = JSON.parse(event.data);
          if (payload.id === id) {
            cleanup();
            if (payload.error) reject(new Error(payload.error.message));
            else resolve(payload.result);
          }
        };
        ws.addEventListener("close", onClose);
        ws.addEventListener("message", onMessage);
        ws.send(JSON.stringify({ id, method, params }));
      });

    await send("Page.enable");
    await send("Runtime.enable");
    // Keep the English copy assertions independent of the host OS locale.
    await send("Page.addScriptToEvaluateOnNewDocument", {
      source: 'localStorage.setItem("tokentracker-locale", "en")',
    });
    await send("Page.navigate", { url: targetUrl });

    let snapshot = null;
    const deadline = Date.now() + 10000;
    while (Date.now() < deadline) {
      await new Promise((resolve) => setTimeout(resolve, 200));
      const evalRes = await send("Runtime.evaluate", {
        expression: `JSON.stringify({
          href: window.location.href,
          pathname: window.location.pathname,
          hostname: window.location.hostname,
          runtimeConfig: window.__TOKENTRACKER_RUNTIME_CONFIG__ || null,
          text: document.body ? document.body.innerText : "",
          htmlLen: document.body ? document.body.innerHTML.length : 0
        })`,
        returnByValue: true,
      });
      snapshot = JSON.parse(evalRes.result.value);
      if (snapshot.text.includes("TOTAL TOKENS") || snapshot.text.includes("untrusted_host") || snapshot.text.includes("TRACK EVERY")) {
        break;
      }
    }
    return snapshot;
  } finally {
    try { ws?.close(); } catch {}
    if (chrome.exitCode === null && chrome.signalCode === null) {
      try {
        if (process.platform !== "win32" && chrome.pid) process.kill(-chrome.pid, "SIGKILL");
        else chrome.kill("SIGKILL");
      } catch {
        try { chrome.kill("SIGKILL"); } catch {}
      }
      await new Promise((resolve) => chrome.once("exit", resolve));
    }
    try {
      fs.rmSync(userDataDir, { recursive: true, force: true, maxRetries: 5, retryDelay: 50 });
    } catch {
      // Ignore transient Chrome helper process cleanup races in /tmp.
    }
  }
}

test("e2e: built frontend bundle renders local usage dashboard (not landing/login) under *.localhost and configured --local-host", async (t) => {
  const upstreamBase = await startMockAuthUpstream(t);
  const srv = await startIsolatedServe(t, {
    extraArgs: ["--local-host", "tokentracker.local"],
    upstreamBase,
  });
  const proxyPort = await startLoopbackProxy(t, srv.port);

  // Deterministic bundle/asset check (runs even without a browser binary)
  const htmlRes = await proxyRequest(proxyPort, {
    path: "/",
    headers: { Host: `tokentracker.localhost:${proxyPort}`, Accept: "text/html" },
  });
  assert.equal(htmlRes.status, 200);
  const entryScriptMatch = htmlRes.body.match(/src="(\/assets\/[^"]+\.js)"/);
  assert.ok(entryScriptMatch, "built index.html must reference an entry JS asset");
  const assetRes = await proxyRequest(proxyPort, {
    path: entryScriptMatch[1],
    headers: { Host: `tokentracker.localhost:${proxyPort}` },
  });
  assert.equal(assetRes.status, 200);
  assert.match(assetRes.headers["content-type"] || "", /javascript/i);

  if (!fs.existsSync(CHROME_BIN)) {
    return t.skip(`headless Chrome binary not found at ${CHROME_BIN}`);
  }

  for (const hostname of ["tokentracker.localhost", "tokentracker.local"]) {
    const snap = await renderPageWithHeadlessChrome(`http://${hostname}:${proxyPort}/`);
    assert.equal(snap.hostname, hostname);
    assert.equal(snap.pathname, "/", `expected / without redirect to /login for ${hostname}`);
    assert.match(snap.text, /TOTAL TOKENS/, `expected local usage dashboard on ${hostname}`);
    assert.match(snap.text, /USAGE TREND/, `expected usage trend card on ${hostname}`);
    assert.doesNotMatch(snap.text, /TRACK EVERY/, `must not render marketing landing on ${hostname}`);
    assert.doesNotMatch(snap.text, /Download for macOS/, `must not render marketing landing on ${hostname}`);
    if (hostname === "tokentracker.local") {
      assert.deepEqual(snap.runtimeConfig?.localHosts, ["tokentracker.local"]);
    }
  }

  // Negative browser check: unconfigured tokentracker.lan returns 403 untrusted_host
  const rejectedSnap = await renderPageWithHeadlessChrome(`http://tokentracker.lan:${proxyPort}/`);
  assert.match(rejectedSnap.text, /untrusted_host/);
});

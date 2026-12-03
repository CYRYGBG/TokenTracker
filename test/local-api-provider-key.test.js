"use strict";

const assert = require("node:assert/strict");
const { EventEmitter } = require("node:events");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { test } = require("node:test");
const { createLocalApiHandler } = require("../src/lib/local-api");
const { readStoredApiKey } = require("../src/lib/provider-api-key-store");
const { resolveZcodeLimitsCachePath } = require("../src/lib/usage-limits");
const { zcodeLimitsCachePath } = require("../src/lib/zcode-limits");

function createRequest({ method = "GET", headers = {}, body } = {}) {
  const req = new EventEmitter();
  req.method = method;
  req.headers = headers;
  process.nextTick(() => {
    if (body != null) req.emit("data", Buffer.from(body));
    req.emit("end");
  });
  return req;
}

function createResponse() {
  return {
    statusCode: null,
    headers: null,
    body: Buffer.alloc(0),
    setHeader(name, value) {
      this.headers = { ...(this.headers || {}), [name]: value };
    },
    writeHead(statusCode, headers) {
      this.statusCode = statusCode;
      this.headers = headers;
    },
    end(chunk) {
      this.body = chunk ? Buffer.from(chunk) : Buffer.alloc(0);
    },
  };
}

async function getLocalAuthToken(handler) {
  const req = createRequest({ method: "GET" });
  const res = createResponse();
  await handler(req, res, new URL("http://127.0.0.1/api/local-auth"));
  assert.equal(res.statusCode, 200);
  return JSON.parse(res.body.toString("utf8")).token;
}

function withHandler(fn) {
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "tt-local-provider-key-"));
  const queuePath = path.join(tmpDir, "queue.jsonl");
  const handler = createLocalApiHandler({ queuePath, trackerDataDir: tmpDir });
  return Promise.resolve()
    .then(() => fn({ handler, trackerDir: tmpDir }))
    .finally(() => fs.rmSync(tmpDir, { recursive: true, force: true }));
}

test("GET /functions/tokentracker-provider-key reports zcode presence without echoing the secret", async () => {
  await withHandler(async ({ handler, trackerDir }) => {
    const prevEnv = process.env.ZCODE_API_KEY;
    delete process.env.ZCODE_API_KEY;
    try {
      const res0 = createResponse();
      const handled0 = await handler(
        createRequest({ method: "GET" }),
        res0,
        new URL("http://127.0.0.1/functions/tokentracker-provider-key?provider=zcode"),
      );
      assert.equal(handled0, true);
      assert.equal(res0.statusCode, 200);
      assert.deepEqual(JSON.parse(res0.body.toString("utf8")), {
        provider: "zcode",
        configured: false,
        source: "none",
      });

      const token = await getLocalAuthToken(handler);
      const resPost = createResponse();
      await handler(
        createRequest({
          method: "POST",
          headers: { "x-tokentracker-local-auth": token },
          body: JSON.stringify({ provider: "zcode", apiKey: "zcode-secret-key-123456" }),
        }),
        resPost,
        new URL("http://127.0.0.1/functions/tokentracker-provider-key"),
      );
      assert.equal(resPost.statusCode, 200);
      assert.deepEqual(JSON.parse(resPost.body.toString("utf8")), {
        ok: true,
        configured: true,
        source: "stored",
      });
      assert.equal(readStoredApiKey({ provider: "zcode", trackerDir }), "zcode-secret-key-123456");

      const res1 = createResponse();
      await handler(
        createRequest({ method: "GET" }),
        res1,
        new URL("http://127.0.0.1/functions/tokentracker-provider-key?provider=zcode"),
      );
      assert.equal(res1.statusCode, 200);
      const body1 = JSON.parse(res1.body.toString("utf8"));
      assert.deepEqual(body1, { provider: "zcode", configured: true, source: "stored" });
      assert.equal(res1.body.toString("utf8").includes("zcode-secret-key-123456"), false);
    } finally {
      if (prevEnv === undefined) delete process.env.ZCODE_API_KEY;
      else process.env.ZCODE_API_KEY = prevEnv;
    }
  });
});

test("POST /functions/tokentracker-provider-key enforces local auth, validates inputs, and clears zcode caches", async () => {
  await withHandler(async ({ handler, trackerDir }) => {
    const outerCache = resolveZcodeLimitsCachePath({ trackerDir });
    const innerCache = zcodeLimitsCachePath({ trackerDir });
    fs.writeFileSync(outerCache, JSON.stringify({ scope: "old", zcode: {} }));
    fs.writeFileSync(innerCache, JSON.stringify({ "builtin:bigmodel-coding-plan": {} }));

    const unauth = createResponse();
    await handler(
      createRequest({
        method: "POST",
        body: JSON.stringify({ provider: "zcode", apiKey: "zcode-secret-key-123456" }),
      }),
      unauth,
      new URL("http://127.0.0.1/functions/tokentracker-provider-key"),
    );
    assert.equal(unauth.statusCode, 401);
    assert.equal(fs.existsSync(outerCache), true);

    const token = await getLocalAuthToken(handler);

    const badProvider = createResponse();
    await handler(
      createRequest({
        method: "POST",
        headers: { "x-tokentracker-local-auth": token },
        body: JSON.stringify({ provider: "unknown", apiKey: "zcode-secret-key-123456" }),
      }),
      badProvider,
      new URL("http://127.0.0.1/functions/tokentracker-provider-key"),
    );
    assert.equal(badProvider.statusCode, 400);

    const badKey = createResponse();
    await handler(
      createRequest({
        method: "POST",
        headers: { "x-tokentracker-local-auth": token },
        body: JSON.stringify({ provider: "zcode", apiKey: "short" }),
      }),
      badKey,
      new URL("http://127.0.0.1/functions/tokentracker-provider-key"),
    );
    assert.equal(badKey.statusCode, 400);

    const ok = createResponse();
    await handler(
      createRequest({
        method: "POST",
        headers: { "x-tokentracker-local-auth": token },
        body: JSON.stringify({ provider: "zcode", apiKey: "zcode-fresh-key-999999" }),
      }),
      ok,
      new URL("http://127.0.0.1/functions/tokentracker-provider-key"),
    );
    assert.equal(ok.statusCode, 200);
    assert.equal(fs.existsSync(outerCache), false, "outer zcode cache should be cleared on key save");
    assert.equal(fs.existsSync(innerCache), false, "inner zcode cache should be cleared on key save");

    const badMethod = createResponse();
    await handler(
      createRequest({ method: "DELETE" }),
      badMethod,
      new URL("http://127.0.0.1/functions/tokentracker-provider-key"),
    );
    assert.equal(badMethod.statusCode, 405);
  });
});

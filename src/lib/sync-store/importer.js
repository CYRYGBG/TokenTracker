// Import side of the fork sync: applies remote devices' documents into a
// per-device merged view under webdav/imports/<machineId>/ and builds the
// cross-device "all devices" view with the merge rules from SYNC_DESIGN §3:
//   - per-device sources: SUM across devices (independent real consumption)
//   - account-level sources (cursor): whole-row MAX per (source, hour, model)
//     across devices — src/lib/account-usage-dedup.js semantics
//   - trae-cn: session-state LWW then aggregate
// Missing keys are never deletions; a later sequence replaces the same key
// (including legitimate downward corrections) for the SAME device only.

const fs = require("node:fs/promises");
const path = require("node:path");

const {
  upsertAccountSessionStates,
  aggregateSessionStates,
  dedupeAccountLevelRows,
} = require("../account-usage-dedup");
const { isAccountLevelSource } = require("../source-metadata");
const { serializeDocument, parseDocument } = require("./format");

const TOKEN_SUM_COLUMNS = [
  "input_tokens",
  "output_tokens",
  "cached_input_tokens",
  "cache_creation_input_tokens",
  "reasoning_output_tokens",
  "total_tokens",
  "billable_total_tokens",
  "total_cost_usd",
  "conversation_count",
];

function importDirFor(rootImportsDir, machineId) {
  return path.join(rootImportsDir, machineId);
}

async function readJsonFile(filePath, fallback) {
  try {
    return JSON.parse(await fs.readFile(filePath, "utf8"));
  } catch {
    return fallback;
  }
}

async function writeJsonAtomic(filePath, value) {
  await fs.mkdir(path.dirname(filePath), { recursive: true });
  const tmp = `${filePath}.tmp-${process.pid}-${Date.now()}`;
  await fs.writeFile(tmp, JSON.stringify(value), { encoding: "utf8", mode: 0o600 });
  await fs.rename(tmp, filePath);
}

function rowSortKey(row) {
  return `${row.source}|${row.model}|${row.hour_start}`;
}

// ---------------------------------------------------------------------------
// Per-device import store: keeps the device's CURRENT merged view (one row per
// key) plus the applied-sequence journal. Rows are whole-record upserts; the
// journal records which base/segments were applied so replays are no-ops.
// ---------------------------------------------------------------------------

function createDeviceImportStore({ importsDir, machineId }) {
  const dir = importDirFor(importsDir, machineId);
  const viewPath = path.join(dir, "buckets.jsonl");
  const projectsPath = path.join(dir, "projects.jsonl");
  const appliedPath = path.join(dir, "applied.json");
  const deviceInfoPath = path.join(dir, "device.json");

  async function loadView(kind) {
    const filePath = kind === "projects" ? projectsPath : viewPath;
    const rows = new Map();
    try {
      const raw = await fs.readFile(filePath, "utf8");
      for (const line of raw.split("\n")) {
        if (!line.trim()) continue;
        try {
          const row = JSON.parse(line);
          rows.set(bucketRowKey(row), row);
        } catch { /* skip torn line; next import rebuilds */ }
      }
    } catch { /* first import */ }
    return rows;
  }

  async function persistView(kind, rowsMap) {
    const filePath = kind === "projects" ? projectsPath : viewPath;
    const rows = Array.from(rowsMap.values()).sort((a, b) =>
      rowSortKey(a) < rowSortKey(b) ? -1 : rowSortKey(a) > rowSortKey(b) ? 1 : 0);
    await fs.mkdir(dir, { recursive: true });
    const tmp = `${filePath}.tmp-${process.pid}-${Date.now()}`;
    await fs.writeFile(tmp, rows.map((row) => JSON.stringify(row)).join("\n") + "\n", {
      encoding: "utf8",
      mode: 0o600,
    });
    await fs.rename(tmp, filePath);
  }

  function bucketRowKey(row) {
    if (row?.kind === "account_session_state") {
      return `state|${row.source}|${row.session_id}`;
    }
    return `${row.source}|${row.model}|${row.hour_start}`;
  }

  function projectRowKey(row) {
    return `${row.project_key}|${row.source}|${row.hour_start}`;
  }

  // Applies one validated document ({header, rows}). Returns a summary.
  // Idempotency + ordering come from a per-kind monotonic high-water mark:
  // a device's sequences strictly increase, so a document applies at most
  // once (seq > high_water) and stale segments can never replay over newer
  // data — even after the journal's own history is compacted away.
  async function applyDocument({ header, rows }) {
    const isProjects = header.kind === "projects";
    const kindKey = isProjects ? "projects_high_water" : "buckets_high_water";
    const journal = await readJsonFile(appliedPath, {
      version: 2, buckets_high_water: 0, projects_high_water: 0,
    });
    const highWater = Number(journal[kindKey] || 0);
    if (Number(header.seq) <= highWater) {
      return { applied: false, reason: "at-or-below-high-water", seq: header.seq };
    }
    const view = await loadView(isProjects ? "projects" : "buckets");
    let upserts = 0;
    for (const row of rows) {
      const key = isProjects ? projectRowKey(row) : bucketRowKey(row);
      view.set(key, row);
      upserts += 1;
    }
    await persistView(isProjects ? "projects" : "buckets", view);
    journal.version = 2;
    journal[kindKey] = Number(header.seq);
    await writeJsonAtomic(appliedPath, journal);
    return { applied: true, upserts, seq: header.seq };
  }

  async function saveDeviceInfo(info) {
    await writeJsonAtomic(deviceInfoPath, info);
  }

  async function readDeviceInfo() {
    return readJsonFile(deviceInfoPath, null);
  }

  async function readMergedBuckets() {
    return Array.from((await loadView("buckets")).values());
  }

  async function readMergedProjects() {
    return Array.from((await loadView("projects")).values());
  }

  async function highWater() {
    const journal = await readJsonFile(appliedPath, {
      buckets_high_water: 0, projects_high_water: 0,
    });
    return {
      buckets: Number(journal.buckets_high_water || 0),
      projects: Number(journal.projects_high_water || 0),
    };
  }

  return {
    dir,
    applyDocument,
    saveDeviceInfo,
    readDeviceInfo,
    readMergedBuckets,
    readMergedProjects,
    highWater,
  };
}

// ---------------------------------------------------------------------------
// Cross-device merge (the "all devices" view).
// ---------------------------------------------------------------------------

// Merges this device's local bucket rows with every remote device's merged
// rows. `localRows` come from the exporter (queue.jsonl dedup view, tagged
// with the local machineId); `remoteDevices` is [{ machineId, rows }].
function mergeBucketsAcrossDevices({ localRows, remoteDevices }) {
  const allRows = [
    ...localRows,
    ...remoteDevices.flatMap((device) => device.rows),
  ];
  const sessionStates = [];
  const perDeviceRows = [];
  for (const row of allRows) {
    if (row?.kind === "account_session_state") sessionStates.push(row);
    else perDeviceRows.push(row);
  }

  // 1. Account-level session states (trae-cn): LWW per (user, source,
  //    session), then aggregate into bucket rows.
  const stateTable = new Map();
  for (const observation of sessionStates) {
    upsertAccountSessionStates(stateTable, [observation]);
  }
  const aggregatedStates = aggregateSessionStates(stateTable);

  // 2. Account-level hourly rows (cursor): whole-row MAX per
  //    (source, hour_start, model) across devices.
  const accountRows = perDeviceRows.filter((row) => isAccountLevelSource(row.source));
  const dedupedAccount = dedupeAccountLevelRows(accountRows);

  // 3. Per-device rows: SUM across devices per (source, model, hour_start).
  const perDevice = perDeviceRows.filter((row) => !isAccountLevelSource(row.source));
  const summed = sumRowsByKey(perDevice);

  // Merge deduped account rows and aggregated states into the summed map
  // without double counting: they occupy account-level keys only.
  const merged = new Map(summed);
  for (const row of dedupedAccount) {
    merged.set(`${row.source}|${row.model}|${row.hour_start}`, row);
  }
  for (const row of aggregatedStates) {
    merged.set(`${row.source}|${row.model}|${row.hour_start}`, row);
  }
  return Array.from(merged.values());
}

function sumRowsByKey(rows) {
  const merged = new Map();
  for (const row of rows) {
    const key = `${row.source}|${row.model}|${row.hour_start}`;
    const prior = merged.get(key);
    if (!prior) {
      merged.set(key, { ...row });
      continue;
    }
    const next = { ...prior };
    for (const column of TOKEN_SUM_COLUMNS) {
      next[column] = Number(prior[column] || 0) + Number(row[column] || 0);
    }
    next.devices = uniqueDevices(prior, row);
    merged.set(key, next);
  }
  return merged;
}

function uniqueDevices(a, b) {
  const devices = new Set([...(a.devices || []), ...(b.devices || [])]);
  if (a.device) devices.add(a.device);
  if (b.device) devices.add(b.device);
  return Array.from(devices).sort();
}

module.exports = {
  createDeviceImportStore,
  mergeBucketsAcrossDevices,
  importDirFor,
  TOKEN_SUM_COLUMNS,
};

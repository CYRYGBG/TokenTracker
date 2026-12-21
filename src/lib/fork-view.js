const fs = require("node:fs/promises");
const path = require("node:path");
const crypto = require("node:crypto");
const durable = require("./fork-store");
const priceFixes = require("./fork-price-fixes");
const exporter = require("./sync-store/exporter");
const privacy = require("./sync-store/privacy");
const {
  createDeviceImportStore,
  mergeBucketsAcrossDevices,
} = require("./sync-store/importer");
const prefs = require("./fork-prefs");
const { getOrCreateMachineId } = require("./machine-id");
async function remote(trackerDir) {
  const importsDir = path.join(trackerDir, "webdav", "imports");
  let entries = [];
  try {
    entries = await fs.readdir(importsDir, { withFileTypes: true });
  } catch (e) {
    if (e.code !== "ENOENT") throw e;
  }
  const devices = [];
  for (const entry of entries.filter((e) => e.isDirectory())) {
    const store = createDeviceImportStore({
      importsDir,
      machineId: entry.name,
    });
    devices.push({
      machineId: entry.name,
      store,
      info: await store.readDeviceInfo(),
    });
  }
  // Preserve the existing offline import channel alongside WebDAV. Prefer
  // WebDAV when the same device is present in both channels.
  const transfer = require("./local-usage-transfer").createLocalUsageTransfer({
    queuePath: path.join(trackerDir, "queue.jsonl"),
    normalizeRow: (r) => r,
    identity: () => ({
      id: getOrCreateMachineId(path.join(trackerDir, "queue.jsonl")),
    }),
  });
  for (const snapshot of await transfer.readImportedDevices())
    if (!devices.some((d) => d.machineId === snapshot.machine.id)) {
      const machineId = snapshot.machine.id;
      devices.push({
        machineId,
        info: {
          id: machineId,
          name: snapshot.machine.name,
          platform: snapshot.machine.platform,
        },
        store: {
          readMergedBuckets: async () =>
            snapshot.rows.map((r) => ({ ...r, device: machineId })),
          readMergedProjects: async () => [],
          readMergedSessions: async () => [],
          readMergedPrefs: async () => [],
          highWater: async () => ({ buckets: snapshot.sequence }),
          sourceHashes: async () => ({}),
        },
      });
    }
  return devices;
}
async function preferences(trackerDir) {
  const devices = await remote(trackerDir);
  const events = [
    ...(await prefs.local(trackerDir)),
    ...(
      await Promise.all(devices.map((d) => d.store.readMergedPrefs()))
    ).flat(),
  ];
  return prefs.resolve(events);
}
async function ownSnapshot(trackerDir, kind, current, keyOf) {
  const wire = await durable.read(
    path.join(trackerDir, "fork-history", `wire-${kind}.json`),
    [],
  );
  const state = await durable.read(
    path.join(trackerDir, "webdav", "state.json"),
    {},
  );
  const unchanged =
    state.input_hashes?.[kind] === exporter.stableRowsHash(current);
  return [
    ...new Map(
      (unchanged ? [...current, ...wire] : [...wire, ...current]).map((r) => [
        keyOf(r),
        r,
      ]),
    ).values(),
  ];
}
async function scope(trackerDir, url) {
  const saved = await durable.read(path.join(trackerDir, "fork-view.json"), {
    device: "all",
  });
  // The official in-card device dropdown sends its selection as the
  // per-request `device_id` param (lib/api buildFilterParams); `device` stays
  // for the older saved-preference flow. Only ids that actually name a device
  // (this machine, a WebDAV import, or the all/local scopes) select it —
  // unknown ids are cloud-era leftovers that must keep the local fallback.
  const requested =
    url?.searchParams.get("device") || url?.searchParams.get("device_id");
  if (requested) {
    if (["all", "local"].includes(requested)) return requested;
    const machineId = getOrCreateMachineId(
      path.join(trackerDir, "queue.jsonl"),
    );
    if (requested === machineId) return requested;
    const known = await remote(trackerDir);
    if (known.some((d) => d.machineId === requested)) return requested;
  }
  return saved.device || "all";
}
// Fingerprint of every file the bucket read path consumes (stats only, no
// content). Clients poll it to learn that a sync published new rows instead of
// re-reading the aggregates on a timer, so surfaces that show the same figure
// — the dashboard headline, its provider cards, the native tray/popover —
// catch up within seconds of the write rather than at their own cadence.
const IMPORT_BUCKET_FILES = ["buckets.json", "buckets.jsonl", "buckets.json.journal"];
async function revisionFiles(trackerDir) {
  const files = [
    path.join(trackerDir, "queue.jsonl"),
    path.join(trackerDir, "local-usage.json"),
    path.join(trackerDir, "fork-history", "wire-buckets.json"),
    path.join(trackerDir, "fork-history", "wire-buckets.json.journal"),
  ];
  let devices = [];
  try {
    devices = (await fs.readdir(path.join(trackerDir, "webdav", "imports"), {
      withFileTypes: true,
    }))
      .filter((entry) => entry.isDirectory())
      .map((entry) => entry.name);
  } catch (e) {
    if (e.code !== "ENOENT") throw e;
  }
  for (const device of devices.sort())
    for (const name of IMPORT_BUCKET_FILES)
      files.push(path.join(trackerDir, "webdav", "imports", device, name));
  return files;
}
// A missing file contributes an empty stamp, so appearing and disappearing
// change the value like any edit does.
async function fileRevision(files) {
  const stamps = await Promise.all(
    files.map(async (file) => {
      try {
        const s = await fs.stat(file, { bigint: true });
        return `${file}:${s.size}:${s.mtimeNs}`;
      } catch (e) {
        if (e.code === "ENOENT") return "";
        throw e;
      }
    }),
  );
  return crypto.createHash("sha1").update(stamps.join("\n")).digest("hex").slice(0, 20);
}
async function revision(trackerDir) {
  return fileRevision(await revisionFiles(trackerDir));
}
// One read+merge pass over the local bucket data and every remote import.
// Report rendering, device usage and scoped queue reads all need the same
// rows, so the snapshot can be computed once and shared; concurrent callers
// of separate requests coalesce onto a single in-flight pass.
const bucketSnapshots = new Map();
async function bucketSnapshot(trackerDir, url) {
  const pending = bucketSnapshots.get(trackerDir);
  if (pending) return pending;
  const task = (async () => {
    // Fingerprint before reading: a write that lands mid-read leaves the stamp
    // behind the rows, so a client comparing against a later poll asks for one
    // more read instead of keeping a mixture of two syncs.
    const dataRevision = await revision(trackerDir);
    const device = await scope(trackerDir, url);
    const machineId = getOrCreateMachineId(path.join(trackerDir, "queue.jsonl"));
    const rawRows = await require("./fork-costs").capture(
      trackerDir,
      await exporter.buildBucketsRows({
        queuePath: path.join(trackerDir, "queue.jsonl"),
        machineId,
      }),
    );
    const localRows = await ownSnapshot(
      trackerDir,
      "buckets",
      rawRows,
      exporter.bucketRowKey,
    );
    const devices = await remote(trackerDir);
    return { device, machineId, localRows, devices, revision: dataRevision };
  })();
  bucketSnapshots.set(trackerDir, task);
  try {
    return await task;
  } finally {
    if (bucketSnapshots.get(trackerDir) === task) bucketSnapshots.delete(trackerDir);
  }
}
async function mergedBucketsFor(snapshot, device) {
  const { machineId, localRows, devices } = snapshot;
  if (device === "local" || device === machineId)
    return mergeBucketsAcrossDevices({ localRows, remoteDevices: [] });
  if (device !== "all" && !devices.some((d) => d.machineId === device))
    throw new Error("selected device unavailable");
  const selected = devices.filter(
    (d) => device === "all" || d.machineId === device,
  );
  return mergeBucketsAcrossDevices({
    localRows: device === "all" ? localRows : [],
    remoteDevices: await Promise.all(
      selected.map(async (d) => ({
        machineId: d.machineId,
        rows: await d.store.readMergedBuckets(),
      })),
    ),
  });
}
async function buckets(trackerDir, url, { snapshot } = {}) {
  const snap = snapshot || (await bucketSnapshot(trackerDir, url));
  return mergedBucketsFor(snap, snap.device);
}
// The rows together with the fingerprint of the files they were read from.
async function bucketsWithRevision(trackerDir, url, { snapshot } = {}) {
  const snap = snapshot || (await bucketSnapshot(trackerDir, url));
  return { rows: await mergedBucketsFor(snap, snap.device), revision: snap.revision };
}
async function projects(trackerDir, url) {
  const device = await scope(trackerDir, url);
  const machineId = getOrCreateMachineId(path.join(trackerDir, "queue.jsonl"));
  const all = [];
  if (["all", "local", machineId].includes(device))
    all.push(
      ...(await ownSnapshot(
        trackerDir,
        "projects",
        exporter.buildProjectsRows({
          projectQueuePath: path.join(trackerDir, "project.queue.jsonl"),
          machineId,
        }),
        exporter.projectRowKey,
      )),
    );
  for (const d of await remote(trackerDir))
    if (device === "all" || device === d.machineId)
      all.push(...(await d.store.readMergedProjects()));
  const pref = await preferences(trackerDir);
  return all.map((r) => ({
    ...r,
    original_project_key: r.project_key,
    project_key: prefs.alias(r.project_key, pref.aliases),
  }));
}
// Whether replacing the durable record with a row read by an incomplete scan
// would take something away. Usage never shrinks. A reading with the same
// usage that ends earlier is a session whose tail was not read. A reading
// that carries more usage always lands, whatever its end time: a record first
// written before any usage was known can end past the session's real end.
function takesAway(row, old) {
  const now = Number(row.total_tokens) || 0;
  const was = Number(old.total_tokens) || 0;
  if (now !== was) return now < was;
  const ended = Date.parse(old.ended_at || "");
  const ends = Date.parse(row.ended_at || "");
  return Boolean(ended && ends && ends < ended);
}
async function collectSessions(
  trackerDir,
  { home, force = false, recheck = false, scan = true } = {},
) {
  if (!scan)
    return durable.read(
      path.join(trackerDir, "fork-history", "sessions.json"),
      [],
    );
  if (require("node:worker_threads").isMainThread) {
    await require("./fork-session-worker").collectSessionHistory({ trackerDir, home, force, recheck });
    return durable.read(path.join(trackerDir, "fork-history", "sessions.json"), []);
  }
  const {
    buildSessionAnalytics,
    mergeSessionFragments,
  } = require("./session-analytics");
  const observed = await buildSessionAnalytics({ home, force, recheck });
  const sessions = mergeSessionFragments([
    // Upstream's session analytics now scans .dsh too (DSH session browser).
    // This fork's DSH history stays owned by fork-dsh-sessions, so drop the
    // analytics-side dsh rows here or every DSH session would double-count.
    ...observed.filter((row) => row?.source !== "dsh"),
    ...(await require("./fork-dsh-sessions").scanDshSessions(home, {
      cacheFile: path.join(trackerDir, "fork-history", "dsh-cache.json"), force,
    })),
  ]);
  // Store upstream fragments as a group, keyed by stable source/session hash.
  // Session browser performs the existing fragment merge once on read.
  const groups = new Map();
  const projectCache = new Map();
  for (const row of sessions) {
    if (!row.session_hash) continue;
    if (
      row.project_ref &&
      (path.isAbsolute(row.project_ref) ||
        path.win32.isAbsolute(row.project_ref))
    ) {
      const meta = await require("./rollout").resolveProjectMetaForPath(
        row.project_ref,
        projectCache,
      );
      row.fork_project_key = privacy.projectIdentity(
        { ...row, project_ref: meta?.projectRef || row.project_ref },
        require("./machine-id").getOrCreateMachineId(
          path.join(trackerDir, "queue.jsonl"),
        ),
      );
    }
    const list = groups.get(row.session_hash) || [];
    list.push(row);
    groups.set(row.session_hash, list);
  }
  const file = path.join(trackerDir, "fork-history", "session-groups.json");
  const snapshot = path.join(trackerDir, "fork-history", "sessions.json");
  const retained = await durable.serial(file, () =>
    // One cross-process transaction covers both derived files; committing
    // them through separate write() calls could interleave with another
    // process's own read-modify-commit between the two.
    durable.withTransaction([file, snapshot], async () => {
      const prior = await durable.read(file, {});
      const before = JSON.stringify(prior);
      // A skipped file only withholds its own session (or leaves a grouped one
      // partially read); an unreadable directory or database leaves a source's
      // rows stale. Neither makes the rows that were read in full unreliable.
      const scanIncomplete = Boolean(observed.skippedFiles || observed.incompleteDirs?.length);
      for (const [key, rows] of groups) {
        const row = rows[0];
        const old = prior[key]?.[0];
        // Incomplete reads cannot take anything away from a durable record: a
        // stale or partial row must never shrink retained history or re-freeze
        // a cost. Growth and re-pricing still land, so one permanently
        // unreadable file cannot freeze every other session at the value first
        // seen.
        if (scanIncomplete && old && takesAway(row, old)) continue;
        // Ignore pricing-only changes when deciding whether usage was revised.
        // The corrections that apply to this session are part of the signature,
        // so history frozen before a correction is re-frozen exactly once.
        const priceFixIds = priceFixes.correctionIds([
          row.model,
          ...(row.model_usage || []).map((m) => m.model),
        ]);
        const signature = JSON.stringify({
          ...(priceFixIds.length ? { price_fixes: priceFixIds } : {}),
          tokens: row.tokens,
          total: row.total_tokens,
          model: row.model,
          start: row.started_at,
          end: row.ended_at,
          models: row.model_usage?.map((m) =>
            Object.fromEntries(
              Object.entries(m).filter(
                ([k]) => k === "model" || k.endsWith("_tokens"),
              ),
            ),
          ),
        });
        // A session recorded while its model had no rate was frozen at zero.
        const gainedRate =
          old && Number(old.fork_frozen_cost_usd ?? old.cost_usd) === 0 && Number(row.cost_usd) > 0;
        row.fork_usage_revision = signature;
        row.fork_frozen_cost_usd =
          old?.fork_usage_revision === signature && !gainedRate
            ? (old.fork_frozen_cost_usd ?? old.cost_usd)
            : row.cost_usd;
        row.cost_usd = row.fork_frozen_cost_usd;
        prior[key] = [row];
      }
      const retained = Object.values(prior).flat();
      let missing = false;
      try {
        await fs.access(snapshot);
      } catch (e) {
        if (e.code === "ENOENT") missing = true;
        else throw e;
      }
      if (before !== JSON.stringify(prior) || missing) {
        await durable.writeUnlocked(file, prior);
        await durable.writeUnlocked(snapshot, retained);
      }
      return retained;
    }),
  );
  return retained;
}
async function sessions(trackerDir, url, { home, scan = true, recheck = false } = {}) {
  const machineId = getOrCreateMachineId(path.join(trackerDir, "queue.jsonl"));
  const device = await scope(trackerDir, url);
  const all = [];
  const localConfig = await durable.read(
    path.join(trackerDir, "webdav", "config.json"),
    {},
  );
  const local = await collectSessions(trackerDir, {
    home,
    scan,
    recheck: recheck || url?.searchParams.get("refresh") === "1",
  });
  if (["all", "local", machineId].includes(device)) {
    const safeLocal = local.map((r) =>
      privacy.session(r, machineId, {
        syncTitles: localConfig.sync_titles !== false,
      }),
    );
    const resolved = await ownSnapshot(
      trackerDir,
      "sessions",
      safeLocal,
      (r) => r.session_hash,
    );
    const originalBySnapshot = new Map(
      safeLocal.map((row, i) => [exporter.stableRowsHash([row]), local[i]]),
    );
    all.push(
      ...resolved.map((r) => {
        // Equal totals do not prove that an old local backup has the recovered
        // model, token categories or price basis. Keep local-only metadata only
        // when its entire sanitized snapshot matches the selected record.
        const original = originalBySnapshot.get(exporter.stableRowsHash([r]));
        return {
          ...(original || r),
          restored: !original,
          device: machineId,
          device_name: localConfig.device_name || require("node:os").hostname(),
          project_key: r.project_key,
        };
      }),
    );
  }
  for (const d of await remote(trackerDir))
    if (device === "all" || device === d.machineId)
      all.push(
        ...(await d.store.readMergedSessions()).map((r) => ({
          ...r,
          device: d.machineId,
          device_name: d.info?.name || d.machineId,
          remote: true,
          project_ref: null,
        })),
      );
  const pref = await preferences(trackerDir);
  return all.map((r) => ({
    ...r,
    project_key: prefs.alias(r.project_key, pref.aliases),
  }));
}
async function devices(trackerDir) {
  const machineId = getOrCreateMachineId(path.join(trackerDir, "queue.jsonl"));
  const config = await durable.read(path.join(trackerDir, "webdav", "config.json"), {});
  return [
    { id: machineId, name: config.deviceName || config.device_name || require("node:os").hostname(), platform: process.platform, local: true },
    ...(await remote(trackerDir)).filter((d) => d.machineId !== machineId)
      .map((d) => ({ ...d.info, id: d.machineId, local: false })),
  ];
}

// Match the official card's device/account split, using the same merged rows
// and account-level deduplication as the dashboard itself. One bucket
// snapshot feeds every per-device total and the account sources instead of a
// fresh full load per device.
async function deviceUsage(trackerDir, inRange, { snapshot } = {}) {
  const { isAccountLevelSource } = require("./source-metadata");
  const known = await devices(trackerDir);
  const state = await durable.read(path.join(trackerDir, "webdav", "state.json"), {});
  const selected = await scope(trackerDir);
  const totals = (rows) => rows.filter(inRange).reduce((sum, row) => ({
    total_tokens: sum.total_tokens + (Number(row.total_tokens) || 0),
    billable_total_tokens: sum.billable_total_tokens + (Number(row.billable_total_tokens ?? row.total_tokens) || 0),
  }), { total_tokens: 0, billable_total_tokens: 0 });
  const snap = snapshot || (await bucketSnapshot(trackerDir));
  const rows = await Promise.all(known.map(async (device) => ({
    id: device.id, machine_id: device.id, device_name: device.name || device.id,
    platform: device.platform, isCurrent: device.local,
    last_synced_at: device.local ? state.last_success_at || null : device.updated_at || null,
    ...totals(
      (device.local
        ? await mergedBucketsFor(snap, "local")
        : (await mergedBucketsFor(snap, device.id)) || []).filter(
        (row) => !isAccountLevelSource(row.source),
      ),
    ),
  })));
  const accounts = new Map();
  for (const row of await mergedBucketsFor(snap, "all")) {
    if (!isAccountLevelSource(row.source) || !inRange(row)) continue;
    const previous = accounts.get(row.source) || [];
    previous.push(row); accounts.set(row.source, previous);
  }
  return { device: selected, current_device_id: known[0].id, devices: rows,
    account_sources: [...accounts].map(([source, values]) => ({ source, ...totals(values) })),
    partial: Boolean(state.last_failure || state.partial), last_failure: state.last_failure || null };
}

module.exports = {
  remote,
  preferences,
  scope,
  bucketSnapshot,
  buckets,
  bucketsWithRevision,
  fileRevision,
  revision,
  projects,
  collectSessions,
  sessions,
  devices,
  deviceUsage,
};

// Block maintenance until the parent has exercised the real HTTP listener.
const init = require("../../src/commands/init");
const sync = require("../../src/commands/sync");
const pricing = require("../../src/lib/pricing");
const telemetry = require("../../src/lib/telemetry");
const scheduler = require("../../src/lib/webdav/scheduler");
pricing.ensurePricingLoaded = async () => {};
telemetry.maybeSendHeartbeat = async () => {};
// Fork: the star CTA is removed; the WebDAV scheduler start is the last
// serve-side maintenance step, so it marks completion for the ordering test.
const realCreate = scheduler.createWebdavScheduler;
scheduler.createWebdavScheduler = (...args) => {
  process.send({ phase: "complete" });
  return realCreate(...args);
};
init.installLocalTrackerApp = async () => {
  process.send({ phase: "install" });
  await new Promise((resolve) => process.once("message", resolve));
};
init.repairRuntimeIntegrations = async () => {
  process.send({ phase: "repair" });
  return { warnings: [] };
};
init.cmdInit = async () => { process.send({ phase: "init" }); };
sync.cmdSync = async () => { process.send({ phase: "sync" }); };
require("../../src/commands/serve").cmdServe(["--port", process.argv[2], "--no-open"])
  .catch((error) => { console.error(error); process.exit(1); });

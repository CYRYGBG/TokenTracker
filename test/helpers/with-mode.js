"use strict";

// Select an edition for the duration of a run: TOKENTRACKER_PERSONAL=1 is the
// personal edition, undefined is compatibility mode. Restores whatever the
// surrounding process had. Code resolves the root folder and the edition every
// time it is asked (not when the module loads), so switching inside a running
// process is enough; anything that must load with the mode already set runs in
// a child process instead (see test/helpers/personal-root-probes.js).
async function withMode(value, run) {
  const saved = process.env.TOKENTRACKER_PERSONAL;
  if (value === undefined) delete process.env.TOKENTRACKER_PERSONAL;
  else process.env.TOKENTRACKER_PERSONAL = value;
  try {
    return await run();
  } finally {
    if (saved === undefined) delete process.env.TOKENTRACKER_PERSONAL;
    else process.env.TOKENTRACKER_PERSONAL = saved;
  }
}

module.exports = { withMode };

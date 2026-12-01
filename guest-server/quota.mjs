import { randomUUID } from 'node:crypto';
import { mkdir, open, readFile, rename, rm } from 'node:fs/promises';
import { dirname } from 'node:path';

const HOUR = 3_600_000;
const DAY = 24 * HOUR;

export class TrialLimit extends Error {
  constructor(code, retryAfter) {
    super(code);
    this.code = code;
    this.retryAfter = retryAfter;
  }
}

// Run one server process per state file. Admissions in that process share this write queue.
export async function openQuota({ quotaFile, dailyLimit, clientLimit, now = Date.now }) {
  await mkdir(dirname(quotaFile), { recursive: true, mode: 0o700 });
  let reserved = await readQuota(quotaFile);
  let clientHour = -1;
  const clientCounts = new Map();
  let writeQueue = Promise.resolve();

  return function reserve(client) {
    const attempt = writeQueue.then(async () => {
      const timestamp = now();
      const day = Math.floor(timestamp / DAY);
      if (reserved.day > day) throw new Error('The quota state is newer than the system clock.');

      const dailyCount = reserved.day === day ? reserved.count : 0;
      if (dailyCount >= dailyLimit) {
        throw new TrialLimit('daily_limit', secondsUntilNext(timestamp, DAY));
      }

      const hour = Math.floor(timestamp / HOUR);
      if (clientHour !== hour) {
        clientHour = hour;
        clientCounts.clear();
      }
      const clientCount = clientCounts.get(client) ?? 0;
      if (clientCount >= clientLimit) {
        throw new TrialLimit('rate_limited', secondsUntilNext(timestamp, HOUR));
      }

      // Persist before contacting the provider. Failed or canceled calls can still incur cost.
      const next = { day, count: dailyCount + 1 };
      await saveQuota(quotaFile, next);
      reserved = next;
      clientCounts.set(client, clientCount + 1);
    });
    writeQueue = attempt.catch(() => {});
    return attempt;
  };
}

function secondsUntilNext(timestamp, period) {
  return Math.ceil((period - timestamp % period) / 1000);
}

async function readQuota(path) {
  try {
    const state = JSON.parse(await readFile(path, 'utf8'));
    if (
      !Number.isSafeInteger(state?.day) || state.day < 0 ||
      !Number.isSafeInteger(state?.count) || state.count < 0
    ) {
      throw new Error('Invalid state');
    }
    return state;
  } catch (error) {
    if (error.code === 'ENOENT') return { day: -1, count: 0 };
    throw new Error('Unable to read the trial quota state. Check the state file before restarting.');
  }
}

async function saveQuota(path, state) {
  const temporary = path + '.' + randomUUID() + '.tmp';
  try {
    const file = await open(temporary, 'wx', 0o600);
    try {
      await file.writeFile(JSON.stringify(state));
      await file.sync();
    } finally {
      await file.close();
    }
    await rename(temporary, path);
  } catch {
    await rm(temporary, { force: true }).catch(() => {});
    throw new Error('Unable to save the trial quota state.');
  }
}

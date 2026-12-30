// Spec: docs/specs/node-compat.md
// Node 24 uvwasi uses the same preview1 subscription and event layout in
// both import namespaces. Do not retain guest memory or host status across calls.
import {rpc, taskSync} from "./bridge.cjs";
import {standardReadiness} from "./stdio.ts";

const BADF = 8, INVAL = 28, IO = 29, NOSYS = 52, OVERFLOW = 61, NOTCAPABLE = 76;
const CLOCK = 0, READ = 1, WRITE = 2, ABSTIME = 1;
export const POLL_FD_READWRITE = 1n << 27n;
const SUBSCRIPTION_SIZE = 48, EVENT_SIZE = 32;
type Rights = (fd: number) => {base: bigint} | undefined;
type Event = {user: bigint; type: number; error: number; hangup?: boolean};
type Alarm = {start: bigint; delay: bigint; user: bigint; index: number};

// uvwasi keeps the first subscription at the minimum delay. A clock's
// position in the map can predate the subscription that ultimately wins.
function earlier(candidate: Alarm, current: Alarm | undefined) {
  return !current || candidate.delay < current.delay ||
    (candidate.delay === current.delay && candidate.index < current.index);
}

// Nanoseconds per tick of the actual host APIs. Both CPU counters come
// from getrusage in microseconds, even when the kernel has a finer clock.
export function clockResolution(id: number): bigint {
  return id === 0 ? 1000000n : id === 1 ? 1n : 1000n;
}

export function clockNow(id: number): bigint {
  if (id === 0) return BigInt(Date.now()) * clockResolution(id);
  if (id === 1) return process.hrtime.bigint();
  const cpu = id === 3 ? process.threadCpuUsage() : process.cpuUsage();
  return BigInt(cpu.user + cpu.system) * clockResolution(id);
}

export function pollOneoff(
  view: DataView, input: number, output: number, count: number, result: number,
  files: ReadonlyMap<number, number>, rights: Rights,
) {
  if (!count) return INVAL;
  if (input + count * SUBSCRIPTION_SIZE > view.byteLength ||
      output + count * EVENT_SIZE > view.byteLength || result + 4 > view.byteLength) return OVERFLOW;
  if (count > 1024) return INVAL;

  // Read every subscription before publishing results. Guest buffers can overlap.
  const alarms = new Map<number, Alarm>();
  const ready: Event[] = [];
  const modes = new Map<number, number>();
  const streams = new Map<number, ReturnType<typeof standardReadiness>>();
  const pending: {file: number; user: bigint; type: number}[] = [];
  function observe(file: number, user: bigint, type: number) {
    const state = streams.get(file) ?? standardReadiness(file);
    streams.set(file, state);
    if (state === "pending") return false;
    ready.push({user, type, error: state === "error" ? IO : 0, hangup: state === "eof"});
    return true;
  }
  for (let i = 0, p = input; i < count; i++, p += SUBSCRIPTION_SIZE) {
    const user = view.getBigUint64(p, true);
    const type = view.getUint8(p + 8);
    const id = view.getUint32(p + 16, true);
    if (type === CLOCK) {
      const flags = view.getUint16(p + 40, true);
      if (id > 3 || (flags & ~ABSTIME)) return INVAL;
      const timeout = view.getBigUint64(p + 24, true);
      const previous = alarms.get(id);
      const start = previous?.start ?? clockNow(id);
      const delay = flags & ABSTIME ? timeout - start : timeout;
      if (!previous || delay < previous.delay) alarms.set(id, {start, delay, user, index:i});
      continue;
    }
    if (type !== READ && type !== WRITE) return INVAL;
    const current = rights(id);
    if (!current) {
      ready.push({user, type, error: BADF});
      continue;
    }
    const required = POLL_FD_READWRITE | (type === READ ? 2n : 64n);
    if ((current.base & required) !== required) return NOTCAPABLE;
    const file = files.get(id);
    if (file === undefined) return NOTCAPABLE;
    if (file < 3) {
      // Descriptor numbers move. Resolve the configured endpoint first,
      // then take one non-consuming snapshot per stream per readiness check.
      if ((file === 0) !== (type === READ)) return NOTCAPABLE;
      if (!observe(file, user, type)) pending.push({file, user, type});
      continue;
    }
    let mode = modes.get(file);
    if (mode === undefined) {
      // The Linux provider rechecks the grant, requires a regular file and
      // reports its actual access mode without consuming bytes or moving it.
      const flags = taskSync("fs.fd.status", [file]);
      if (!Number.isInteger(flags)) return NOSYS;
      mode = flags & 3;
      modes.set(file, mode);
    }
    if (mode !== 2 && mode !== (type === READ ? 0 : 1)) return NOTCAPABLE;
    ready.push({user, type, error: 0});
  }

  // Match uvwasi's preference for descriptor events, then the earliest timer.
  if (!ready.length) {
    let due: Alarm | undefined;
    let wait: bigint | undefined;
    for (const [id, alarm] of alarms) {
      const remaining = alarm.delay - (clockNow(id) - alarm.start);
      if (remaining <= 0n) {
        if (earlier(alarm, due)) due = alarm;
      } else if (id < 2 && (wait === undefined || remaining < wait)) {
        wait = remaining;
      }
    }
    if (!due) {
      // A pending stream or CPU clock must not hide an eligible timer.
      // Only a wall or monotonic delay can drive the interruptible wait.
      // Recheck every clock after waking, never infer CPU time from sleep.
      if (wait === undefined || wait > BigInt(Number.MAX_SAFE_INTEGER)) return NOSYS;
      if (rpc("wasi_clock_wait", Number(wait)) !== true) return NOSYS;
      for (const [id, alarm] of alarms) {
        if (clockNow(id) - alarm.start >= alarm.delay && earlier(alarm, due)) due = alarm;
      }
      streams.clear();
      for (const {file, user, type} of pending) observe(file, user, type);
    }
    if (!ready.length) {
      if (!due) return NOSYS;
      ready.push({user: due.user, type: CLOCK, error: 0});
    }
  }
  view.setUint32(result, ready.length, true);
  for (const {user, type, error, hangup} of ready) {
    view.setBigUint64(output, user, true);
    view.setUint16(output + 8, error, true);
    view.setUint8(output + 10, type);
    if (type !== CLOCK) {
      // Like uvwasi, report readiness without a byte-count estimate.
      view.setBigUint64(output + 16, 0n, true);
      view.setUint16(output + 24, hangup ? 1 : 0, true);
    }
    output += EVENT_SIZE;
  }
  return 0;
}

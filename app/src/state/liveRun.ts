// Who reads live values right now. The backend has one loop with one list of
// values, but several pages use it: each says here what it wants, the loop
// reads all of it and ends when nobody wants anything. Without this a page
// that stopped its values stopped those of the others too. When a lost
// connection comes back by itself, the same values go on.
import { useEffect, useRef } from "react";
import { call, on } from "../api";
import { createStore, useStore } from "../lib/store";

export type LiveUser = "live" | "gauges" | "board" | "drive" | "ev" | "trip" | "performance" | "xray" | "j1939" | "assistant";

interface Want {
  pids: readonly number[];
  // Keys of manufacturer and own values.
  custom: readonly number[];
  // Only these values are read, as fast as it goes; the others go on after.
  alone: boolean;
}

// These go on after a break. Not the trip, which waits until the VIN says that
// it is the same car (TripPage.tsx), and not
// the timed run: with a gap it has no time worth showing. The driving mode
// starts by itself as soon as a car is there.
const GO_ON: readonly LiveUser[] = ["live", "gauges", "ev", "xray", "j1939"];

const wants = createStore<Partial<Record<LiveUser, Want>>>({});
// Counts every start and stop. A busy backend reports an older one long after
// the next was asked for, and that says nothing about who reads now.
let run = 0;
let wired = false;
// What was read when the link was lost, until it is back.
let waiting: Partial<Record<LiveUser, Want>> = {};
const ended = new Set<(users: LiveUser[]) => void>();

const users = () => (Object.keys(wants.get()) as LiveUser[]).filter((u) => wants.get()[u]);

function endAll(): void {
  const all = users();
  if (all.length === 0) return;
  wants.set(Object.fromEntries(all.map((u) => [u, undefined])));
  for (const fn of [...ended]) fn(all);
}

function wire(): void {
  if (wired) return;
  wired = true;
  on("closed", ({ lost }) => {
    const before = wants.get();
    waiting = lost ? Object.fromEntries(GO_ON.filter((u) => before[u]).map((u) => [u, before[u]])) : {};
    endAll();
  });
  on("connected", ({ again }) => {
    const back = waiting;
    waiting = {};
    if (!again || Object.keys(back).length === 0) return;
    wants.set(back);
    void apply();
  });
  on("live_state", (state) => {
    // Ended without a page asking: a scan or a check needed the adapter.
    if (!state.running && state.run === run) endAll();
  });
}

async function apply(): Promise<void> {
  wire();
  run++;
  const all = users().map((u) => wants.get()[u]!);
  if (all.length === 0) {
    await call("stop_live", { run });
    return;
  }
  const alone = all.filter((w) => w.alone);
  const read = alone.length > 0 ? alone : all;
  const custom = [...new Set(read.flatMap((w) => w.custom))];
  const pids = [...new Set(read.flatMap((w) => w.pids))];
  // Beside a timed run the backend does not look for new fault codes either.
  const start = call("start_live", { pids, timing: alone.length > 0, run });
  // Always sent: an empty list ends the values of a page that stopped.
  const more = call("start_custom_poll", { keys: custom });
  await Promise.all([start, more]);
}

export function startLive(user: LiveUser, pids: readonly number[], more: { custom?: readonly number[]; alone?: boolean } = {}): Promise<void> {
  wants.set({ [user]: { pids, custom: more.custom ?? [], alone: more.alone ?? false } });
  return apply();
}

// Other values for a page whose measurement runs or waits for the link.
export async function changeLive(user: LiveUser, pids: readonly number[]): Promise<void> {
  if (waiting[user]) waiting[user] = { ...waiting[user], pids };
  else if (wants.get()[user]) await startLive(user, pids);
}

export async function stopLive(user: LiveUser): Promise<void> {
  delete waiting[user];
  if (!wants.get()[user]) return;
  wants.set({ [user]: undefined });
  await apply();
}

export const liveRunning = (user: LiveUser): boolean => !!wants.get()[user];

// The same news for code outside a page: something else has ended the
// measurement, or the link is gone. Returns how to stop listening.
export function onLiveEnded(user: LiveUser, fn: () => void): () => void {
  const heard = (list: LiveUser[]) => {
    if (list.includes(user)) fn();
  };
  ended.add(heard);
  return () => void ended.delete(heard);
}

// Whether the measurement of this page runs. `onEnded`: something else has
// ended it, not the page itself.
export function useLiveRun(user: LiveUser, onEnded?: () => void): boolean {
  const latest = useRef(onEnded);
  latest.current = onEnded;
  useEffect(() => {
    const fn = (list: LiveUser[]) => {
      if (list.includes(user)) latest.current?.();
    };
    ended.add(fn);
    return () => void ended.delete(fn);
  }, [user]);
  return useStore(wants, (s) => !!s[user]);
}

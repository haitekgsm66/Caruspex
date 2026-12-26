// The readings of the connected car for the assistant.
import { on } from "../api";
import { onLiveEnded, startLive, stopLive } from "../state/liveRun";
import type { Source } from "./talk";

export function carSource(): Source {
  return {
    listen(rows, ended) {
      const off = [on("live_values", (e) => rows(e.rows)), onLiveEnded("assistant", ended)];
      return () => off.forEach((fn) => fn());
    },
  };
}

export const startReading = (pids: readonly number[], custom: readonly number[]) => startLive("assistant", pids, { custom });
export const stopReading = () => void stopLive("assistant").catch(() => undefined);

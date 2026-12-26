// The example conversation: a made up diesel whose filter is full of soot. It
// shows what the assistant does without a car, and runs by itself. Nothing
// here is measured, and the page says so the whole time.
import type { LiveRow } from "../api";
import { COOLANT, DPF_PIDS, limitsFor, PRESSURE, REGENERATING, RPM, TRIGGER } from "./dpf";
import type { DpfCase } from "./dpfTalk";
import type { Source } from "./talk";

const row = (pid: number, value: number): LiveRow => ({
  pid, name: "", unit: "", text: "", value, warn: false, time: 0, displayMin: 0, displayMax: 0,
});

export const exampleCase = (meaning: string, car: string): DpfCase => ({
  code: "P2463", meaning, codes: ["P2463"], car, limits: limitsFor(""), maker: {}, supported: DPF_PIDS,
});

// Each measurement listens once, so the third call is the third measurement.
export function exampleSource(): Source {
  let step = 0;
  return {
    listen(rows) {
      step++;
      const now = step;
      let ticks = 0;
      const timer = setInterval(() => {
        ticks++;
        const wave = Math.sin(ticks * 1.7);
        const started = now > 1 && (now > 2 || ticks > 5);
        const rpm = !started ? 0 : now === 2 ? 820 + 6 * wave : Math.min(3000, 820 + ticks * 220) + 15 * wave;
        const coolant = now === 1 ? 58 : now === 2 ? Math.min(82, 58 + ticks * 0.9) : 84;
        const kpa = !started ? 0.04 + 0.01 * wave : now === 2 ? 1.7 + 0.05 * wave : (rpm / 3000) * 7.4 + 0.1 * wave;
        rows([row(RPM, rpm), row(COOLANT, coolant), row(PRESSURE, kpa), row(REGENERATING, 0), row(TRIGGER, 97)]);
      }, 400);
      return () => clearInterval(timer);
    },
  };
}

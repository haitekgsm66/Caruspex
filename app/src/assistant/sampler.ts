// Collects one measurement of the assistant: waits until the engine is in the
// state the step asks for, then keeps the wanted value for some seconds. Pure,
// the caller hands in the readings and the time.
import type { LiveRow } from "../api";

export const liveKey = (pid: number, sub: number): number => pid | (sub << 8);

// A reading older than this says nothing about now: the loop asks one value
// after the other, on a K-line a round takes a while.
const FRESH_MS = 6000;
const MIN_SAMPLES = 3;

export interface Condition {
  key: number;
  min?: number;
  max?: number;
}

export interface StepSpec {
  // All have to hold while it is measured.
  conditions: readonly Condition[];
  // The value to keep, in the unit the caller converts to.
  value: number;
  convert?: (row: LiveRow) => number | undefined;
  seconds: number;
}

export function median(values: readonly number[]): number {
  const s = [...values].sort((a, b) => a - b);
  const mid = s.length >> 1;
  return s.length % 2 ? s[mid]! : (s[mid - 1]! + s[mid]!) / 2;
}

export class Sampler {
  private readonly latest = new Map<number, { value: number; at: number }>();
  private samples: number[] = [];
  private since: number | null = null;

  constructor(private readonly spec: StepSpec) {}

  feed(rows: readonly LiveRow[], now: number): void {
    for (const row of rows) {
      // A row with a reason is a value the car did not give.
      if (row.reason || !Number.isFinite(row.value)) continue;
      this.latest.set(row.pid, { value: row.value, at: now });
      if (row.pid !== this.spec.value) continue;
      if (!this.holds(now)) continue;
      const value = this.spec.convert ? this.spec.convert(row) : row.value;
      if (value === undefined) continue;
      this.since ??= now;
      this.samples.push(value);
    }
    if (this.since !== null && !this.holds(now)) this.restart();
  }

  // Whether the engine is in the wanted state right now.
  holds(now: number): boolean {
    return this.spec.conditions.every((c) => {
      const v = this.latest.get(c.key);
      return !!v && now - v.at <= FRESH_MS && v.value >= (c.min ?? -Infinity) && v.value <= (c.max ?? Infinity);
    });
  }

  reading(key: number): number | undefined {
    return this.latest.get(key)?.value;
  }

  // 0 to 1.
  progress(now: number): number {
    if (this.since === null) return 0;
    const time = (now - this.since) / (this.spec.seconds * 1000);
    return Math.max(0, Math.min(1, time, this.samples.length / MIN_SAMPLES));
  }

  // The median, once it was measured long enough.
  result(now: number): number | undefined {
    return this.progress(now) >= 1 ? median(this.samples) : undefined;
  }

  private restart(): void {
    this.samples = [];
    this.since = null;
  }
}

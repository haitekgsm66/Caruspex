// What the assistant knows about a particulate filter fault: which codes open
// the conversation, what is measured when, the limits and where each comes
// from, and what the readings mean. Data and pure rules only; the
// conversation itself, with its words, is in dpfTalk.ts.
//
// Rules for a limit:
//  - it names its source, "own" for a judgement of this project;
//  - `verified` only when a maker's document or measurements on that car
//    back it. As long as it is not, no result tells anybody to buy a part;
//  - a limit for one brand goes into LIMITS before the general entry and
//    then counts for that brand.
import { liveKey } from "./sampler";

// Codes the guided measurement fits.
const FILTER_CODES = /^P(2002|2003|244A|244B|245[2-689]|2463)$/;
// The differential pressure sensor itself: what it measures cannot be trusted.
const PRESSURE_SENSOR = /^P245[2-6]$/;
// Exhaust gas temperature sensors and the EGR. With one of these stored the
// engine control unit may hold the regeneration back.
const HOLDS_BACK = /^P(040[0-9]|054[4-9]|203[1-6]|208[014])$/;

export const isFilterCode = (code: string): boolean => FILTER_CODES.test(code);
export const isPressureSensorCode = (code: string): boolean => PRESSURE_SENSOR.test(code);
export const holdsRegenerationBack = (code: string): boolean => HOLDS_BACK.test(code);

// Mode 01 values (crates/caruspex-data, pids/table.rs).
export const COOLANT = liveKey(0x05, 0);
export const RPM = liveKey(0x0c, 0);
export const PRESSURE = liveKey(0x7a, 0); // kPa
export const REGENERATING = liveKey(0x8b, 0); // 1 while it runs
export const TRIGGER = liveKey(0x8b, 4); // percent up to the next regeneration
export const DPF_PIDS: readonly number[] = [0x05, 0x0c, 0x7a, 0x8b];

export interface Limits {
  // Differential pressure in kPa with a warm engine and no load.
  idle: readonly [number, number];
  rev: readonly [number, number];
  // With the engine off the sensor has to be this close to zero, in kPa.
  zero: number;
  source: string;
  verified: boolean;
}

// The general entry: 2 to 10 mbar at idle and 30 to 40 mbar at 3000 rpm, both
// from one article of a tool maker that itself says to compare with the values
// of the car maker. The tolerance at zero is our own.
const GENERAL: Limits = {
  idle: [0.2, 1.0],
  rev: [3.0, 4.0],
  zero: 0.5,
  source: "https://www.snapon.com/EN/UK/Diagnostics/News-Centre/technical-focus/Understanding-and-diagnosing-DPF-systems",
  verified: false,
};

export const LIMITS: readonly { brand: string; limits: Limits }[] = [];

export function limitsFor(brand: string): Limits {
  const wanted = brand.trim().toLowerCase();
  return LIMITS.find((l) => l.brand.toLowerCase() === wanted)?.limits ?? GENERAL;
}

// The share of the way to the next regeneration that counts as full or as
// nearly empty. Our own judgement.
export const TRIGGER_FULL = 80;
export const TRIGGER_LOW = 40;

// The engine is warm from here on, and what counts as idle and as 3000 rpm.
export const WARM = 70;
export const IDLE_RPM: readonly [number, number] = [500, 1200];
export const REV_RPM: readonly [number, number] = [2700, 3400];

export interface Readings {
  // Medians in kPa.
  zero?: number;
  idle?: number;
  rev?: number;
  trigger?: number;
}

export type Cause =
  // The sensor, its hoses or its wiring: nothing else can be judged yet.
  | "sensor"
  // The pressure does not follow the engine: hose off, or a broken filter.
  | "flat"
  // Too much back pressure, with much soot, with little, or without a word
  // from the car about the soot.
  | "soot"
  | "ash"
  | "clogged"
  // The pressure is fine right now.
  | "normal"
  // Not enough was measured.
  | "unknown";

export interface Verdict {
  cause: Cause;
  // The readings speak clearly, or they are only a hint.
  clear: boolean;
}

// Below this share of the lowest usual value at 3000 rpm nothing builds up.
const FLAT_SHARE = 1 / 3;
// So far above the usual range that the inexact limits no longer matter.
const CLEARLY = 1.5;

export function judge(codes: readonly string[], r: Readings, limits: Limits): Verdict {
  if (r.zero !== undefined && Math.abs(r.zero) > limits.zero) {
    return { cause: "sensor", clear: Math.abs(r.zero) > limits.zero * 2 };
  }
  if (codes.some(isPressureSensorCode)) return { cause: "sensor", clear: false };
  if (r.idle === undefined && r.rev === undefined) return { cause: "unknown", clear: false };

  const over = Math.max((r.rev ?? 0) / limits.rev[1], (r.idle ?? 0) / limits.idle[1]);
  if (over > 1) {
    const clear = over >= CLEARLY;
    if (r.trigger === undefined) return { cause: "clogged", clear };
    if (r.trigger >= TRIGGER_FULL) return { cause: "soot", clear };
    if (r.trigger <= TRIGGER_LOW) return { cause: "ash", clear };
    return { cause: "clogged", clear };
  }
  // Only the higher engine speed can tell: at idle nearly nothing is normal.
  if (r.rev === undefined) return { cause: "unknown", clear: false };
  if (r.rev < limits.rev[0] * FLAT_SHARE) return { cause: "flat", clear: r.rev < limits.idle[0] };
  return { cause: "normal", clear: false };
}

// --- Values of the car maker ----------------------------------------------------------

// OBDb names its values in English in every language. Only values that say
// what they are without doubt, the first that fits.
export interface MakerValue {
  key: number;
  name: string;
  unit: string;
  alarm?: boolean;
}

const MAKER = {
  pressure: /^(diesel )?particulate filter (differential|delta) pressure$/i,
  soot: /^(diesel particulate filter soot mass|diesel particulate filter soot measured|soot mass measured|soot mass calculated)$/i,
  distance: /^(diesel particulate filter,? )?(distance since last (dpf )?regen(eration)?|km since last successful regeneration)$/i,
} as const;

const KPA: Record<string, number> = { kpa: 1, hpa: 0.1, mbar: 0.1, bar: 100, pa: 0.001 };

export const toKpa = (value: number, unit: string): number | undefined => {
  const factor = KPA[unit.trim().toLowerCase()];
  return factor === undefined ? undefined : value * factor;
};

export interface MakerKeys {
  pressure?: MakerValue;
  soot?: MakerValue;
  distance?: MakerValue;
}

export function makerKeys(values: readonly MakerValue[]): MakerKeys {
  // A value that can set off the alarm is never read without being picked.
  const quiet = values.filter((v) => !v.alarm);
  const find = (name: RegExp, fits: (unit: string) => boolean) => quiet.find((v) => name.test(v.name) && fits(v.unit.trim().toLowerCase()));
  return {
    pressure: find(MAKER.pressure, (u) => u in KPA),
    soot: find(MAKER.soot, (u) => u === "g"),
    distance: find(MAKER.distance, (u) => u === "km"),
  };
}

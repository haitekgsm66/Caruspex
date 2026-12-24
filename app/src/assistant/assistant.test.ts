// The rules of the assistant, its measurement and whole conversations, with
// readings handed in as the backend sends them.
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { LiveRow } from "../api";
import { emit, link } from "../api/mock/runtime";
import { call } from "../api";
import { navStore } from "../shell/nav";
import { session, startSession } from "../state/session";
import { COOLANT, isFilterCode, judge, limitsFor, makerKeys, PRESSURE, REGENERATING, RPM, toKpa, TRIGGER } from "./dpf";
import { Sampler } from "./sampler";
import { askAssistant, askForService, showExample } from "./start";
import { choose, endTalk, talkStore } from "./talk";

const row = (pid: number, value: number, reason?: string): LiveRow => ({
  pid, name: "", unit: "", text: "", value, warn: false, time: 0, displayMin: 0, displayMax: 0, reason,
});
const general = limitsFor("");

describe("what the readings mean", () => {
  const cause = (r: Parameters<typeof judge>[1], codes = ["P2463"]) => judge(codes, r, general).cause;

  it("trusts nothing else while the sensor is off at zero", () => {
    expect(cause({ zero: 2, idle: 3, rev: 9, trigger: 100 })).toBe("sensor");
    expect(cause({ zero: -2 })).toBe("sensor");
    expect(cause({ zero: 0, idle: 3, rev: 9 }, ["P2002", "P2453"])).toBe("sensor");
  });
  it("tells soot from ash only when the car says how full it is", () => {
    expect(cause({ zero: 0, idle: 2, rev: 8, trigger: 95 })).toBe("soot");
    expect(cause({ zero: 0, idle: 2, rev: 8, trigger: 10 })).toBe("ash");
    expect(cause({ zero: 0, idle: 2, rev: 8, trigger: 60 })).toBe("clogged");
    expect(cause({ zero: 0, idle: 2, rev: 8 })).toBe("clogged");
  });
  it("sees a pressure that does not follow the engine", () => {
    expect(cause({ zero: 0, idle: 0.1, rev: 0.1 }, ["P2002"])).toBe("flat");
  });
  it("does not call idle alone normal", () => {
    expect(cause({ zero: 0, idle: 0.5 })).toBe("unknown");
    expect(cause({ zero: 0 })).toBe("unknown");
    expect(cause({ zero: 0, idle: 0.5, rev: 3.5 })).toBe("normal");
  });
  it("speaks of a hint just above the guide value", () => {
    expect(judge([], { idle: 0.9, rev: 4.4 }, general).clear).toBe(false);
    expect(judge([], { idle: 0.9, rev: 7 }, general).clear).toBe(true);
  });
  it("opens for filter codes only", () => {
    expect(["P2002", "P244A", "P244B", "P2452", "P2459", "P2463"].every(isFilterCode)).toBe(true);
    expect(["P2457", "P0420", "P0401", "P24630"].some(isFilterCode)).toBe(false);
  });
});

describe("values of the car maker", () => {
  it("takes only what is named without doubt, in a unit it knows, and never one that can set off the alarm", () => {
    const v = (key: number, name: string, unit: string, alarm = false) => ({ key, name, unit, alarm });
    const keys = makerKeys([
      v(1, "Diesel particulate filter differential pressure, dynamic offset", "hPa"),
      v(2, "Diesel particulate filter differential pressure", "V"),
      v(3, "Diesel particulate filter differential pressure", "hPa", true),
      v(4, "Diesel particulate filter differential pressure", "hPa"),
      v(5, "Soot mass measured", "g"),
      v(6, "Distance since last regeneration", "km"),
    ]);
    expect([keys.pressure?.key, keys.soot?.key, keys.distance?.key]).toEqual([4, 5, 6]);
    expect(toKpa(40, "hPa")).toBeCloseTo(4);
    expect(toKpa(40, "V")).toBeUndefined();
  });
});

describe("one measurement", () => {
  const spec = { conditions: [{ key: RPM, min: 2700, max: 3400 }], value: PRESSURE, seconds: 2 };
  it("starts over when the engine leaves the wanted state", () => {
    const s = new Sampler(spec);
    s.feed([row(RPM, 3000), row(PRESSURE, 9)], 0);
    s.feed([row(RPM, 1000), row(PRESSURE, 1)], 1000);
    expect(s.progress(1000)).toBe(0);
    for (const t of [2000, 3000, 4000]) s.feed([row(RPM, 3000), row(PRESSURE, 4)], t);
    expect(s.result(4000)).toBe(4);
  });
  it("does not count a value the car did not give, nor an old one", () => {
    const s = new Sampler(spec);
    for (const t of [0, 1000, 2000]) s.feed([row(RPM, 3000), row(PRESSURE, 0, "no value")], t);
    expect(s.result(2000)).toBeUndefined();
    expect(s.holds(9000)).toBe(false);
  });
});

const said = () => talkStore.get().messages.map((m) => m.text).join("\n");
const tap = async (id: string) => {
  await vi.waitFor(() => expect(talkStore.get().choices.map((c) => c.id)).toContain(id), 3000);
  choose(talkStore.get().choices.find((c) => c.id === id)!);
};

describe("conversations", () => {
  startSession();
  // Already on the page: going there would need the history of a browser.
  navStore.set({ page: "assistant" });
  beforeEach(async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    await call("open_demo", { protocolOrder: "6" });
    await vi.waitFor(() => expect(session.get().connected).toBe(true), 5000);
  });
  afterEach(async () => {
    endTalk();
    await call("close_adapter");
    vi.useRealTimers();
  });

  // The readings a car sends, over the same event as the backend.
  const drive = async (rpm: number, kpa: number, more: LiveRow[] = [], seconds = 10) => {
    for (let i = 0; i < seconds * 2; i++) {
      emit("live_values", { rows: [row(RPM, rpm), row(COOLANT, 85), row(PRESSURE, kpa), ...more] });
      await vi.advanceTimersByTimeAsync(500);
    }
  };
  // The demo car is a petrol one: it has no filter, so its own values stay out.
  const diesel = () => {
    session.set({ supportedPids: [0x05, 0x0c, 0x7a, 0x8b] });
    askAssistant("P2463");
  };
  const ready = async () => {
    await tap("go");
    clearInterval(link.liveTimer);
  };

  it("measures by itself, names the cause and ends its reading", async () => {
    diesel();
    await vi.waitFor(() => expect(link.livePids).toEqual([0x05, 0x0c, 0x7a, 0x8b]), 3000);
    await ready();
    await drive(0, 0.03, [], 5);
    await drive(820, 1.8);
    await drive(3000, 7.5, [row(TRIGGER, 96)], 7);
    await vi.waitFor(() => expect(talkStore.get().running).toBe(false), 3000);
    expect(said()).toContain("voller Ruß");
    const note = talkStore.get().messages.at(-1)!;
    expect(note.note).toBe(true);
    expect(note.lines!.join()).toContain("75 mbar");
    expect(link.liveTimer).toBe(0);
  });

  it("stops while the filter burns itself clean", async () => {
    diesel();
    await ready();
    await drive(820, 3, [row(REGENERATING, 1)], 2);
    await vi.waitFor(() => expect(talkStore.get().running).toBe(false), 3000);
    expect(said()).toContain("Regeneration");
    expect(said()).not.toContain("Ergebnis");
  });

  it("says so when the link is lost", async () => {
    diesel();
    await ready();
    await vi.advanceTimersByTimeAsync(500);
    await call("close_adapter");
    await vi.waitFor(() => expect(said()).toContain("keine Werte mehr"), 3000);
  });

  it("does not guess for a car without the pressure", async () => {
    session.set({ supportedPids: [0x05, 0x0c] });
    askAssistant("P2463");
    await vi.waitFor(() => expect(said()).toContain("raten will ich nicht"), 3000);
  });

  it("tells what the lexicon knows about any other code", async () => {
    askAssistant("P0420");
    await vi.waitFor(() => expect(said()).toContain("nur für den Partikelfilter"), 3000);
    expect(said()).toContain("P0420");
  });

  it("runs the example to its end", async () => {
    showExample();
    await tap("go");
    await vi.advanceTimersByTimeAsync(60_000);
    await vi.waitFor(() => expect(talkStore.get().running).toBe(false), 3000);
    expect(talkStore.get().example).toBe(true);
    expect(said()).toContain("voller Ruß");
  });

  it("does not reset the service reminder before the work is done", async () => {
    askForService();
    await tap("no");
    await vi.waitFor(() => expect(said()).toContain("lass die Anzeige stehen"), 3000);
  });
});

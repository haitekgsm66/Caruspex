// The hint after a failure: once per problem and run, never on the road,
// and what the interface hands over for the report.
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";

const handlers = new Map<string, (payload: never) => void>();
const calls: { name: string; args: unknown }[] = [];
vi.mock("../api", async (original) => ({
  ...(await original<typeof import("../api")>()),
  on: (name: string, fn: (payload: never) => void) => {
    handlers.set(name, fn);
    return () => handlers.delete(name);
  },
  call: (name: string, args: unknown) => {
    calls.push({ name, args });
    if (name === "problem_reports") return Promise.resolve({ receiver: false, waiting: [], sent: [] });
    if (name === "problem_draft") return Promise.resolve("the report");
    return Promise.resolve(null);
  },
}));
const toasts: unknown[][] = [];
vi.mock("../components/Toast", () => ({ toast: (...args: unknown[]) => toasts.push(args) }));

import { navStore } from "../shell/nav";
import { BRAND } from "../brand";
import { problemMailUrl } from "../shell/ProblemDialog";
import { driving, noticeFailure, problemInput, problemKey, problemStore, startProblems } from "./problem";
import { session, settingsStore } from "./session";

const fire = (name: string, payload: unknown) => handlers.get(name)!(payload as never);
const settle = () => new Promise((r) => setTimeout(r, 0));

beforeAll(async () => {
  vi.stubGlobal("window", { addEventListener: () => undefined, removeEventListener: () => undefined });
  startProblems();
  await settle();
});

afterEach(() => {
  toasts.length = 0;
  calls.length = 0;
  navStore.set({ page: "start" });
  problemStore.set({ receiver: false, open: null });
});

describe("the hint after a failure", () => {
  it("comes once per problem", () => {
    fire("failed", { error: "COM3 does not answer", link: "serial" });
    fire("failed", { error: "COM4 does not answer", link: "serial" });
    expect(toasts).toHaveLength(2);
    expect(String(toasts[0]![0])).toContain("COM3 does not answer\n");
    // The same problem at another port: the error, but no question again.
    expect(toasts[1]![0]).toBe("COM4 does not answer");
  });

  it("numbers do not make a new problem", () => {
    expect(problemKey("connect", "COM3: 5 tries")).toBe(problemKey("connect", "COM12: 7 tries"));
    expect(problemKey("connect", "a")).not.toBe(problemKey("lost", "a"));
  });

  it("asks nothing in driving mode, and later still does", () => {
    navStore.set({ page: "drive" });
    fire("closed", { lost: "The adapter is gone" });
    expect(toasts[0]![0]).toBe("The adapter is gone");
    expect(toasts[0]![3]).toBeUndefined();
    navStore.set({ page: "start" });
    expect(noticeFailure({ kind: "lost", error: "The adapter is gone" })).toBeTruthy();
  });

  it("asks nothing for the demo car", () => {
    session.set({ route: { kind: "demo", device: "" } });
    expect(noticeFailure({ kind: "error", error: "demo trouble" })).toBeUndefined();
    session.set({ route: null });
  });

  it("a cancelled scan is no failure", () => {
    fire("uds_scan_finished", { present: 0, withFaults: 0, cancelled: true, note: "" });
    expect(toasts).toHaveLength(0);
    fire("uds_scan_finished", { present: 0, withFaults: 0, cancelled: false, note: "" });
    expect(toasts).toHaveLength(1);
  });

  it("a moving car counts as driving for a minute", () => {
    // Long ago, so the tests after this one stand still.
    vi.useFakeTimers({ now: Date.now() - 3_600_000 });
    fire("live_values", { rows: [{ pid: 0x0d, value: 42 }] });
    expect(driving()).toBe(true);
    vi.advanceTimersByTime(61_000);
    expect(driving()).toBe(false);
    vi.useRealTimers();
  });
});

describe("by itself", () => {
  it("sends only with the setting on and somebody to send to", async () => {
    const sends = () => calls.filter((c) => c.name === "problem_send").length;
    const auto = { ...settingsStore.get().values, autoReport: true };
    settingsStore.set({ values: auto });
    expect(noticeFailure({ kind: "error", error: "no receiver" })).toBeTruthy();
    await settle();
    expect(sends()).toBe(0);
    problemStore.set({ receiver: true });
    expect(noticeFailure({ kind: "error", error: "with receiver" })).toBeUndefined();
    await settle();
    expect(sends()).toBe(1);
    settingsStore.set({ values: { ...auto, autoReport: false } });
    expect(noticeFailure({ kind: "error", error: "setting off" })).toBeTruthy();
    await settle();
    expect(sends()).toBe(1);
  });
});

describe("the report", () => {
  it("knows the car of a lost connection", () => {
    session.set({ connected: true, adapter: "ELM327 v1.5", protocol: "ISO 15765-4", route: { kind: "ble", device: "AA:BB" }, vin: "X" });
    session.set({ connected: false, adapter: "", protocol: "", route: null, vin: "" });
    const input = problemInput({ kind: "lost", error: "gone", failed: true }, "", "");
    expect(input).toMatchObject({ link: "ble", adapter: "ELM327 v1.5", protocol: "ISO 15765-4" });
    // The address of the adapter is not even handed over.
    expect(JSON.stringify(input)).not.toContain("AA:BB");
    expect(problemInput({ kind: "manual", error: "" }, "", "").adapter).toBe("");
  });

  it("goes to the own mail address with the own words only", () => {
    const url = problemMailUrl(" It stops & hangs ".repeat(100), "Problem");
    expect(url.startsWith(`mailto:${BRAND.mail}?subject=`)).toBe(true);
    // Windows cuts longer links.
    expect(url.length).toBeLessThan(2000);
    expect(new URL(url).searchParams.get("body")).toContain("It stops & hangs");
  });
});

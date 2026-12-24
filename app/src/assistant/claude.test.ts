// The chat with Claude against a service that answers from a script. The
// requests are the ones the program really makes.
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { call, type LiveRow } from "../api";
import { emit, link } from "../api/mock/runtime";
import { navStore } from "../shell/nav";
import { session, startSession } from "../state/session";
import setup from "../../../server/asistan/asistan-1.json";
import { TOOL_NAMES } from "./aiTools";
import { VERSION } from "./claude";
import { withoutVin } from "./contact";
import { askAssistant, writeToAssistant } from "./start";
import { choose, endTalk, talkStore } from "./talk";

type Body = { version: number; device: string; chat: string; language: string; messages: { role: string; content: unknown }[] };

const text = (t: string) => ({ type: "text", text: t });
const use = (id: string, name: string, input: unknown) => ({ type: "tool_use", id, name, input });
const reply = (content: unknown[], stop_reason = "end_turn") => ({ id: "msg", type: "message", role: "assistant", content, stop_reason, usage: { input_tokens: 1, output_tokens: 1 } });

const asked: Body[] = [];
let script: { status?: number; body: unknown }[] = [];
const plan = (...answers: unknown[]) => (script = answers.map((body) => ({ body })));

const said = () => talkStore.get().messages.map((m) => m.text).join("\n");
const until = (fn: () => void) => vi.waitFor(fn, 4000);
const lastResult = () => {
  const block = (asked.at(-1)!.messages.at(-1)!.content as { content: string }[])[0]!;
  return JSON.parse(block.content) as Record<string, unknown>;
};
const row = (pid: number, value: number, name: string): LiveRow => ({ pid, name, unit: "", text: "", value, warn: false, time: 0, displayMin: 0, displayMax: 0 });

vi.mock("./consent", () => ({ mayWrite: async () => true }));

describe("the chat with Claude", () => {
  startSession();
  navStore.set({ page: "assistant" });
  beforeEach(async () => {
    asked.length = 0;
    vi.stubGlobal("fetch", async (_url: string, init: { body: string }) => {
      asked.push(JSON.parse(init.body) as Body);
      const next = script.shift();
      if (!next) throw new Error("nothing planned");
      return new Response(JSON.stringify(next.body), { status: next.status ?? 200 });
    });
    await call("open_demo", { protocolOrder: "6" });
    await until(() => expect(session.get().connected).toBe(true));
    await until(() => expect(session.get().supportedPids.length).toBeGreaterThan(0));
  });
  afterEach(async () => {
    endTalk();
    await call("close_adapter");
    vi.unstubAllGlobals();
  });

  it("looks at the car, asks with buttons and hands the answer back", async () => {
    plan(reply([use("a", "get_car", {})], "tool_use"), reply([use("b", "ask_user", { question: "Läuft der Motor?", answers: ["Ja", "Nein"] })], "tool_use"), reply([text("Gut.")]));
    void writeToAssistant("Er ruckelt");
    await until(() => expect(talkStore.get().choices.map((c) => c.label)).toEqual(["Ja", "Nein"]));
    const car = lastResult();
    expect(car.connected).toBe(true);
    expect(Object.keys(car.live_values as object)).toContain("0C");
    expect(JSON.stringify(asked)).not.toContain(session.get().vin || "no vin yet");
    choose(talkStore.get().choices[0]!);
    await until(() => expect(said()).toContain("Gut."));
    expect(lastResult()).toEqual({ answer: "Ja" });
    expect(talkStore.get().hears).toBe(true);
    // Each request goes on where the one before ended.
    expect(asked[2]!.messages.slice(0, asked[1]!.messages.length)).toEqual(asked[1]!.messages);
    expect(new Set(asked.map((b) => b.chat)).size).toBe(1);
    expect(asked[0]).toMatchObject({ version: VERSION, language: "de" });
  });

  it("reads values itself, only those at the engine speed it wants, and stops reading", async () => {
    plan(reply([use("a", "read_live_values", { ids: ["05", "7A"], seconds: 3, rpm_min: 2500, rpm_max: 3500 })], "tool_use"), reply([text("Fertig.")]));
    void writeToAssistant("Miss bitte");
    await until(() => expect(talkStore.get().measuring).not.toBeNull());
    clearInterval(link.liveTimer);
    const drive = async (rpm: number, coolant: number, times: number) => {
      for (let i = 0; i < times; i++) {
        emit("live_values", { rows: [row(0x0c, rpm, "rpm"), row(0x05, coolant, "coolant")] });
        await new Promise((r) => setTimeout(r, 250));
      }
    };
    await drive(800, 10, 4);
    expect(talkStore.get().measuring!.holds).toBe(false);
    await drive(3000, 90, 15);
    await until(() => expect(said()).toContain("Fertig."));
    const result = lastResult() as { values: { name: string; min: number }[]; not_offered: string[] };
    expect(result.values.find((v) => v.name === "coolant")!.min).toBe(90);
    expect(result.not_offered).toEqual(["7A"]);
    expect(link.liveTimer).toBe(0);
  }, 15_000);

  it("does not run what a refused or cut off answer wanted, and can go on", async () => {
    plan(reply([use("a", "ask_user", { question: "Falsch", answers: [] })], "max_tokens"), reply([text("Jetzt.")]));
    void writeToAssistant("Hallo");
    await until(() => expect(talkStore.get().choices).toHaveLength(1));
    expect(said()).not.toContain("Falsch");
    choose(talkStore.get().choices[0]!);
    await until(() => expect(said()).toContain("Jetzt."));
    expect(asked[1]!.messages).toEqual(asked[0]!.messages);
  });

  it("leads to a person when the server says no, without the frame number", async () => {
    script = [{ status: 403, body: { error: { type: "limit_total" } } }];
    void writeToAssistant("Hallo");
    await until(() => expect(said()).toContain("macht gerade Pause"));
    const link = new URL(talkStore.get().messages.at(-1)!.link!.url);
    expect(link.host).toBe("wa.me");
    expect(link.searchParams.get("text")).toContain("P0");
    expect(link.searchParams.get("text")).not.toContain(session.get().vin || "no vin yet");
  });

  it("takes the page of a broken web server for a refusal", async () => {
    vi.stubGlobal("fetch", async () => new Response("<html>500</html>", { status: 500 }));
    void writeToAssistant("Hallo");
    await until(() => expect(said()).toContain("nicht erreichbar"));
  });

  it("hands over with the summary Claude wrote", async () => {
    plan(reply([use("a", "show_contact", { sentence: "Schreib den Fachleuten.", summary: "LTFT 17 %, Falschluft?" })], "tool_use"), reply([text("Viel Erfolg.")]));
    void writeToAssistant("Hallo");
    await until(() => expect(said()).toContain("Viel Erfolg."));
    const message = talkStore.get().messages.find((m) => m.text === "Schreib den Fachleuten.")!;
    expect(new URL(message.link!.url).searchParams.get("text")).toContain("LTFT 17 %, Falschluft?");
  });

  it("shows the lexicon first and asks Claude only when wanted", async () => {
    plan(reply([text("Ich sehe nach.")]));
    askAssistant("P0420");
    await until(() => expect(talkStore.get().choices).toHaveLength(1));
    expect(asked).toHaveLength(0);
    choose(talkStore.get().choices[0]!);
    await until(() => expect(said()).toContain("Ich sehe nach."));
    expect(JSON.stringify(asked[0]!.messages)).toContain("Hilf mir bei dem Fehler P0420");
    expect(JSON.stringify(asked[0]!.messages)).toContain("earlier_on_this_page");
  });

  it("knows what was said before on the page", async () => {
    plan(reply([text("Eins.")]));
    talkStore.set({ messages: [{ from: "assistant", text: "Ergebnis: verstopft", lines: ["75 mbar"] }] });
    void writeToAssistant("Und jetzt?");
    await until(() => expect(said()).toContain("Eins."));
    expect(JSON.stringify(asked[0]!.messages)).toContain("75 mbar");
    expect(said()).toContain("Ergebnis: verstopft");
  });
});

describe("what goes along with the server", () => {
  it("knows every tool the server offers, and no other", () => {
    expect(setup.tools.map((t) => t.name)).toEqual([...TOOL_NAMES]);
  });
  it("never sends a frame number", () => {
    expect(withoutVin("mein Golf WVWZZZ1KZAW123456 ruckelt")).toBe("mein Golf [VIN] ruckelt");
    expect(withoutVin("Fahrzeugdiagnosen P0171")).toBe("Fahrzeugdiagnosen P0171");
  });
});

// What Claude can do in the chat: look at what the program knows about the
// car, read values and show buttons. Everything here only reads; there is no
// tool that writes to the car, and the VIN never goes into an answer.
import type Anthropic from "@anthropic-ai/sdk";
import type { LiveRow, PidInfo } from "../api";
import { call } from "../api";
import { localeNumber, translator } from "../i18n";
import { PAGES } from "../shell/pages";
import { allFaults } from "../state/allFaults";
import { session } from "../state/session";
import { startReading, stopReading } from "./carSource";
import { isFilterCode, RPM } from "./dpf";
import { median } from "./sampler";
import { filterCheck, WHATSAPP_LINK } from "./start";
import { talkStore, type Talk } from "./talk";

const tr = translator("caruspex::Assistant");

export const MOST_VALUES = 8;
const MOST_SECONDS = 20;
// How long it waits for the engine speed asked for.
const WAIT_SECONDS = 60;

const text = (description: string) => ({ type: "string", description }) as const;

// In a fixed order, and the same in every request of a conversation.
export const TOOLS: Anthropic.Beta.Messages.BetaTool[] = [
  {
    name: "get_car",
    description:
      "What the program knows about the connected car right now: whether it is connected, make, model and year, every stored fault code with its text and control unit, freeze frames, readiness, and the live values this car offers with their ids. Call it before you give advice about the car, and again after the user connected or cleared something.",
    input_schema: { type: "object", properties: {}, additionalProperties: false },
  },
  {
    name: "look_up_code",
    description: "The entry of the built-in lexicon for a fault code: meaning, whether one may drive on, common causes and what to check.",
    input_schema: { type: "object", properties: { code: text("The code, for example P0171") }, required: ["code"], additionalProperties: false },
  },
  {
    name: "read_live_values",
    description:
      "Reads live values from the car for some seconds and returns minimum, median and maximum of each. Read them yourself instead of asking the user for numbers. If the engine has to run, be warm or be held at a speed, first tell the user in ask_user and wait for the answer. With rpm_min or rpm_max it waits up to a minute until the engine speed is in that range and counts only what was read inside it.",
    input_schema: {
      type: "object",
      properties: {
        ids: { type: "array", items: { type: "string" }, description: `Ids from get_car, such as "0C". At most ${MOST_VALUES}, fewer read faster.` },
        seconds: { type: "integer", description: `How long, 3 to ${MOST_SECONDS}` },
        rpm_min: { type: "integer" },
        rpm_max: { type: "integer" },
      },
      required: ["ids", "seconds"],
      additionalProperties: false,
    },
  },
  {
    name: "check_particulate_filter",
    description:
      "Runs the guided measurement of the diesel particulate filter: it leads the user through engine off, warm idle and 3000 rpm, shows the result itself and returns it. Use it for particulate filter codes instead of measuring by hand.",
    input_schema: { type: "object", properties: { code: text("The particulate filter code stored in the car") }, required: ["code"], additionalProperties: false },
  },
  {
    name: "ask_user",
    description: "Asks the user one question with two to four short answers to tap. The user can also type something else. Use it for every question and before every step the user has to do at the car.",
    input_schema: {
      type: "object",
      properties: { question: text("One question or instruction, in the language of the user"), answers: { type: "array", items: { type: "string" }, description: "Short answers, in the same language" } },
      required: ["question", "answers"],
      additionalProperties: false,
    },
  },
  {
    name: "show_page",
    description: "Shows a button that opens a page of this program, for something the user does there: connect the car, clear codes, look at the service instructions.",
    input_schema: {
      type: "object",
      properties: { page: { type: "string", enum: ["connect", "faults", "health", "service", "battery", "xray"] }, sentence: text("One sentence that says what to do there") },
      required: ["page", "sentence"],
      additionalProperties: false,
    },
  },
  {
    name: "show_contact",
    description: "Shows a button that opens WhatsApp to the publisher of this program, a specialist for control units who does teach-in, coding and repair, often remotely. Use it when the fault needs that, not for every fault.",
    input_schema: { type: "object", properties: { sentence: text("One sentence that says what to write to them") }, required: ["sentence"], additionalProperties: false },
  },
];

const hex = (pid: number) => pid.toString(16).toUpperCase().padStart(2, "0");

let table: readonly PidInfo[] | null = null;

async function getCar(): Promise<unknown> {
  const s = session.get();
  if (!s.connected) return { connected: false };
  table ??= await call("pid_table");
  const names = new Map<number, string>();
  for (const p of table) {
    if (s.supportedPids.includes(p.pid) && !names.has(p.pid)) names.set(p.pid, `${p.title ?? p.name}${p.unit ? ` (${p.unit})` : ""}`);
  }
  return {
    connected: true,
    truck: s.j1939,
    car: s.identity ? { title: s.identity.title, year: s.identity.year || undefined, brand: s.identity.brand } : "unknown",
    fault_memory_read: s.haveFaults,
    faults: allFaults(s).map((f) => ({ code: f.code, kind: f.kind, text: f.text, unit: f.ecu || undefined })),
    warning_light_on: s.status?.valid ? s.status.mil : undefined,
    tests_not_finished: s.status?.valid ? s.status.monitorNames.filter((_, i) => !s.status!.monitorReady[i]) : undefined,
    freeze_frames: s.freezeFrames.slice(0, 3).map((f) => ({ code: f.dtc, values: f.values.filter((v) => !v.reason).map((v) => `${v.name}: ${v.text || v.value} ${v.unit}`.trim()) })),
    live_values: s.j1939 ? "not available for trucks here" : Object.fromEntries([...names].map(([pid, name]) => [hex(pid), name])),
  };
}

interface Wanted {
  ids: string[];
  seconds: number;
  rpm_min?: number;
  rpm_max?: number;
}

function wantedValues(input: Record<string, unknown>): Wanted | string {
  const { ids, seconds, rpm_min, rpm_max } = input;
  if (!Array.isArray(ids) || ids.length === 0 || ids.length > MOST_VALUES || !ids.every((id) => typeof id === "string" && /^[0-9A-Fa-f]{2}$/.test(id))) {
    return `ids: 1 to ${MOST_VALUES} ids from get_car`;
  }
  const number = (v: unknown) => v === undefined || (typeof v === "number" && Number.isFinite(v));
  if (typeof seconds !== "number" || !number(rpm_min) || !number(rpm_max)) return "seconds, rpm_min and rpm_max are numbers";
  return { ids: ids as string[], seconds: Math.max(3, Math.min(MOST_SECONDS, seconds)), rpm_min: rpm_min as number | undefined, rpm_max: rpm_max as number | undefined };
}

async function readValues(talk: Talk, input: Record<string, unknown>): Promise<unknown> {
  const want = wantedValues(input);
  if (typeof want === "string") return { error: want };
  const s = session.get();
  if (!s.connected) return { error: "not connected to a car" };
  if (s.j1939) return { error: "not available for trucks" };
  const pids = [...new Set(want.ids.map((id) => parseInt(id, 16)))];
  const missing = pids.filter((p) => !s.supportedPids.includes(p));
  const there = pids.filter((p) => s.supportedPids.includes(p));
  if (there.length === 0) return { error: "this car offers none of these values" };
  const byRpm = want.rpm_min !== undefined || want.rpm_max !== undefined;
  const read = byRpm && !there.includes(RPM) ? [RPM, ...there] : there;

  const seen = new Map<number, { row: LiveRow; values: number[] }>();
  const latest = new Map<number, LiveRow>();
  const reasons = new Map<string, string>();
  const low = want.rpm_min ?? 0;
  const high = want.rpm_max ?? Infinity;
  const range = want.rpm_max === undefined ? tr("mindestens %1 U/min", localeNumber(low)) : tr("%1 bis %2 U/min", localeNumber(low), localeNumber(high));
  try {
    await startReading(read, []);
    const how = await talk.watch({
      seconds: want.seconds,
      wait: byRpm ? WAIT_SECONDS : 15,
      title: tr("Ich lese Werte aus dem Auto"),
      waiting: byRpm ? tr("Bring den Motor auf %1 und halte ihn dort.", range) : tr("Ich warte auf die ersten Werte ..."),
      working: byRpm ? tr("Ich messe, bitte so lassen ...") : tr("Einen Moment, ich messe ..."),
      skip: { id: "skip", label: tr("Abbrechen") },
      rows(rows) {
        for (const row of rows) {
          if (!read.includes(row.pid & 0xff)) continue;
          if (row.reason) reasons.set(row.name, row.reason);
          else latest.set(row.pid, row);
        }
        const rpm = latest.get(RPM)?.value;
        const holds = latest.size > 0 && (!byRpm || (rpm !== undefined && rpm >= low && rpm <= high));
        if (holds) {
          for (const row of rows) {
            if (row.reason || !latest.has(row.pid)) continue;
            const entry = seen.get(row.pid) ?? { row, values: [] };
            entry.row = row;
            entry.values.push(row.value);
            seen.set(row.pid, entry);
          }
        }
        return holds;
      },
      shown: () => [...latest.values()].slice(0, 4).map((r) => `${r.name}: ${r.text || localeNumber(r.value, 1)} ${r.unit}`.trim()).join("\n"),
    });
    if (how === "lost") return { error: "the connection to the car was lost" };
    if (how === "skipped" && seen.size === 0) return { error: "the user cancelled the measurement" };
    if (seen.size === 0) return { error: byRpm ? "the engine speed was never in the range" : "the car sent no values" };
    const round = (v: number) => Math.round(v * 100) / 100;
    return {
      ended: how,
      values: [...seen.values()].map(({ row, values }) => ({
        name: row.name,
        unit: row.unit || undefined,
        ...(row.text ? { last: row.text } : { min: round(Math.min(...values)), median: round(median(values)), max: round(Math.max(...values)) }),
        samples: values.length,
      })),
      not_offered: missing.length > 0 ? missing.map(hex) : undefined,
      no_value: reasons.size > 0 ? Object.fromEntries(reasons) : undefined,
    };
  } finally {
    stopReading();
  }
}

const isText = (v: unknown): v is string => typeof v === "string" && v.trim() !== "";

// Runs one tool. What went wrong is part of the answer, so Claude can go on.
export async function runTool(talk: Talk, name: string, raw: unknown): Promise<{ content: string; failed: boolean }> {
  const input = (typeof raw === "object" && raw !== null ? raw : {}) as Record<string, unknown>;
  const result = await answer(talk, name, input);
  const failed = typeof result === "object" && result !== null && "error" in result;
  return { content: JSON.stringify(result), failed };
}

async function answer(talk: Talk, name: string, input: Record<string, unknown>): Promise<unknown> {
  switch (name) {
    case "get_car":
      return getCar();
    case "look_up_code": {
      if (!isText(input.code)) return { error: "code is missing" };
      const info = await call("lookup_dtc", { code: input.code.trim().toUpperCase(), brand: session.get().identity?.codeBrand ?? "" });
      return info.known ? { text: info.text, drive_on: info.advice, causes: info.causes, checks: info.checks } : { error: "the lexicon does not know this code" };
    }
    case "read_live_values":
      return readValues(talk, input);
    case "check_particulate_filter": {
      if (!isText(input.code) || !isFilterCode(input.code)) return { error: "this is no particulate filter code" };
      const before = talkStore.get().messages.length;
      await filterCheck(talk, input.code);
      return { shown_to_user: talkStore.get().messages.slice(before).map((m) => [m.text, ...(m.lines ?? [])].join("\n")) };
    }
    case "ask_user": {
      const answers = Array.isArray(input.answers) ? input.answers.filter(isText).slice(0, 4) : [];
      if (!isText(input.question)) return { error: "question is missing" };
      talk.say(input.question);
      return { answer: await talk.hear(answers) };
    }
    case "show_page": {
      const page = PAGES.find((p) => p.id === input.page);
      if (!page || !isText(input.sentence)) return { error: "there is no such page" };
      talk.say(input.sentence, { page: { id: page.id, label: page.label() } });
      return { shown: true };
    }
    case "show_contact":
      if (!isText(input.sentence)) return { error: "sentence is missing" };
      talk.say(input.sentence, { link: WHATSAPP_LINK });
      return { shown: true };
    default:
      return { error: "there is no such tool" };
  }
}

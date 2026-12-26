// The test report after "Alles auslesen": how Caruspex did on this car, for
// the list "Tested with". What is in it is noted when the window opens, so
// unplugging the adapter does not take it away. The backend cleans it like
// any report (problem_draft); the user sends it, nothing goes out by itself.
import { call, type ConnectRoute, type FaultRow, type ProblemInput, type UdsEcuRow } from "../api";
import { BRAND } from "../brand";
import { createStore } from "../lib/store";
import { isActive, unitName } from "../lib/unitFaults";
import { problemInput } from "./problem";
import { readAllStore, type ReadAllState, STEPS } from "./readAll";
import { session, type SessionState } from "./session";

const FORM = `${BRAND.repository}/issues/new`;
const MAIL = `mailto:${BRAND.mail}`;

// GitHub takes about 8000 characters in an address, the mail programs of
// Windows about 2000.
const FORM_MOST = 7000;
const MAIL_MOST = 1900;

export type Answer = "" | "yes" | "no";

export interface Answers {
  car: Answer;
  lamp: Answer;
  // The fault codes are in the report only when the user wants that.
  codes: boolean;
  words: string;
}

export interface TestRun {
  input: ProblemInput;
  // One of the choices in .github/ISSUE_TEMPLATE/test-report.yml, or empty.
  adapterKind: string;
  // What the car said about its engine light; null when it was not read.
  lamp: boolean | null;
  known: boolean;
  lines: string[];
  codes: string[];
}

// The cleaned report, as far as it is used here.
interface Cleaned {
  app: string;
  system: string;
  words?: string;
  adapter?: string;
  protocol?: string;
  brand?: string;
  model?: string;
  year?: number;
  details?: string[];
}

export const testReportStore = createStore<{ open: TestRun | null }>({ open: null });

export function openTestReport(): void {
  testReportStore.set({ open: testRun(session.get(), readAllStore.get()) });
}

export function closeTestReport(): void {
  testReportStore.set({ open: null });
}

// Empty where the program cannot tell: a serial port may be a cable or
// Bluetooth, and the user knows which.
export function adapterKind(route: ConnectRoute | null, adapter: string, brand: string): string {
  if (/STN|OBDLink/i.test(adapter)) return "OBDLink / STN chip";
  switch (route?.kind) {
    case "ble":
      return "ELM327 over Bluetooth LE";
    case "tcp":
      return "ELM327 over Wi-Fi";
    case "enet":
      return brand === "BMW" || brand === "MINI" ? "BMW ENET cable" : "DoIP cable";
    case "dcan":
      return "K+DCAN cable (D-CAN)";
    case "can": {
      const kinds: Record<string, string> = {
        j2534: "J2534 PassThru",
        slcan: "SLCAN (CANable, USBtin, CANUSB)",
        socketcan: "SocketCAN (Linux)",
        pcan: "PEAK PCAN (Windows)",
        kvaser: "Kvaser (Windows)",
      };
      return kinds[route.device.split(":")[0]!] ?? "";
    }
    default:
      return "";
  }
}

function codesOf(faults: FaultRow[], units: UdsEcuRow[]): string[] {
  const codes = new Set(faults.map((f) => f.code));
  for (const unit of units) for (const d of unit.dtcs) if (isActive(d)) codes.add(d.code);
  return [...codes];
}

// In English, whatever the language of the interface: the maintainers read
// it. Only the names of the control units are as the user sees them.
export function testRun(s: SessionState, read: ReadAllState): TestRun {
  const lines: string[] = [];
  const names = { car: "Recognising the car", faults: "Fault memory and readiness", units: "Every control unit" };
  for (const id of STEPS) {
    const state = read.steps?.[id];
    if (!state) continue;
    const seconds = read.seconds[id];
    lines.push(`${names[id]}: ${state}${seconds === undefined ? "" : `, ${seconds} s`}`);
  }
  if (read.unitsNote) lines.push(`Note: ${read.unitsNote}`);
  const choices = s.identity?.choices.length ?? 0;
  if (choices > 1) lines.push(`The VIN fits ${choices} models.`);
  if (s.haveFaults) lines.push(`Faults in the engine memory: ${s.faults.length}`);
  if (s.status?.valid) {
    const ready = s.status.monitorReady;
    lines.push(`Readiness tests: ${ready.length}, open: ${ready.filter((r) => !r).length}`);
  }
  if (s.udsEcus.length > 0) lines.push(`Control units that answered: ${s.udsEcus.length}`);
  for (const u of s.udsEcus) {
    const id = u.request.toString(16).toUpperCase();
    // Some units have only their address for a name.
    const name = unitName(u).includes(id) ? unitName(u) : `${unitName(u)} (${id})`;
    lines.push(`- ${name}: ${u.dtcsRead ? "faults read" : "faults not readable"}`);
  }
  if (s.udsLeftOut.length > 0) lines.push(`Not asked because of the alarm: ${s.udsLeftOut.map((u) => u.name).join(", ")}`);
  return {
    input: problemInput({ kind: "test", error: "" }, "", ""),
    adapterKind: adapterKind(s.route, s.adapter, s.identity?.brand ?? ""),
    lamp: s.status?.valid ? s.status.mil : null,
    known: s.identity?.known ?? false,
    lines,
    codes: codesOf(s.faults, s.udsEcus),
  };
}

// The report as the user reads it, out of the cleaned one.
export function reportText(r: Cleaned): string {
  const car = [r.model || r.brand || "not recognised", r.year].filter(Boolean).join(", ");
  return [
    `Test report from ${BRAND.name} ${r.app} on ${r.system}`,
    `Car: ${car}`,
    `Adapter: ${r.adapter || "?"}`,
    `Protocol: ${r.protocol || "?"}`,
    ...(r.words ? ["", "What did not work or was wrong:", r.words] : []),
    "",
    ...(r.details ?? []),
  ].join("\n");
}

export interface TestReport {
  text: string;
  form: string;
}

export async function makeTestReport(run: TestRun, answers: Answers): Promise<TestReport> {
  const lines: string[] = [];
  if (answers.car) lines.push(`The right car: ${answers.car}`);
  if (answers.lamp && run.lamp !== null) lines.push(`Engine light ${run.lamp ? "on" : "off"}, as in the car: ${answers.lamp}`);
  lines.push(...run.lines);
  if (answers.codes && run.codes.length > 0) lines.push(`Fault codes: ${run.codes.join(", ")}`);
  const input = { ...run.input, words: answers.words, details: lines.join("\n") };
  const cleaned = JSON.parse(await call("problem_draft", { input })) as Cleaned;
  const text = reportText(cleaned);
  return { text, form: formUrl(cleaned, run.adapterKind, text) };
}

// The whole lines from the start that fit into an address.
export function fitting(text: string, most: number): string {
  if (encodeURIComponent(text).length <= most) return text;
  const lines = text.split("\n");
  let used = encodeURIComponent("...").length;
  let n = 0;
  for (; n < lines.length; n++) {
    used += encodeURIComponent(`${lines[n]}\n`).length;
    if (used > most) break;
  }
  return [...lines.slice(0, n), "..."].join("\n");
}

function formUrl(r: Cleaned, kind: string, text: string): string {
  const fields: [string, string][] = [
    ["template", "test-report.yml"],
    ["title", `Test report: ${r.model || "unknown car"}`],
    ["car", r.model ?? ""],
    ["year", r.year ? String(r.year) : ""],
    ["interface", kind],
    ["adapter", r.adapter ?? ""],
    ["system", `${r.app} on ${r.system}`],
  ];
  const start = fields
    .filter(([, value]) => value)
    .map(([key, value]) => `${key}=${encodeURIComponent(value)}`)
    .join("&");
  const details = fitting(text, FORM_MOST - FORM.length - start.length);
  return `${FORM}?${start}&details=${encodeURIComponent(details)}`;
}

// `whole` is false when the report is too long for the address of a mail;
// the user pastes it then.
export function mailUrl(text: string): { url: string; whole: boolean } {
  const first = text.split("\n").find((l) => l.startsWith("Car: ")) ?? "";
  const start = `${MAIL}?subject=${encodeURIComponent(`Test report: ${first.slice("Car: ".length)}`)}`;
  const url = `${start}&body=${encodeURIComponent(text.replaceAll("\n", "\r\n"))}`;
  return url.length <= MAIL_MOST ? { url, whole: true } : { url: start, whole: false };
}

// Connecting, the fault memory, vehicle details, the live loop, raw
// commands and recording, as the C++ Worker does them with the demo car.
// Real hardware is not reachable from a browser, so every other way of
// connecting answers the way the Worker does when nothing is found.
import { t } from "../../i18n";
import type { CycleMonitorRow, FaultRow, FreezeFrameRow, LiveRow, StatusRow } from "../types";
import { driveCycleHelp } from "./areas/diagnose";
import {
  ADAPTER_VERSION,
  DEMO_VIN,
  PROTOCOL_TEXT,
  simulate,
  type Sample,
} from "./car";
import { connectHelp, type ConnectFacts } from "./advice";
import { L } from "./core";
import { describeDtc } from "./dtc";
import { keysOfPid, liveRow, SUPPORTED_PIDS } from "./pids";
import { appSeconds, busy, car, emit, link, log, wait, type PartialHandlers } from "./runtime";

const W = "caruspex::Worker";

function engineEcu(): string {
  return L("Motor (7E8)", "Engine (7E8)");
}

const MONITORS_B = [
  { mask: 0x01, de: "Verbrennungsaussetzer", en: "Misfire" },
  { mask: 0x02, de: "Kraftstoffsystem", en: "Fuel system" },
  { mask: 0x04, de: "Bauteilüberwachung", en: "Comprehensive components" },
];
const MONITORS_C = [
  { mask: 0x01, de: "Katalysator", en: "Catalyst" },
  { mask: 0x02, de: "Katalysatorheizung", en: "Heated catalyst" },
  { mask: 0x04, de: "Tankentlüftung", en: "Evaporative system" },
  { mask: 0x08, de: "Sekundärluft", en: "Secondary air system" },
  { mask: 0x10, de: "Klimaanlage", en: "A/C refrigerant" },
  { mask: 0x20, de: "Lambdasonde", en: "Oxygen sensor" },
  { mask: 0x40, de: "Lambdasondenheizung", en: "Oxygen sensor heater" },
  { mask: 0x80, de: "Abgasrückführung", en: "EGR system" },
];

// PID 41 of the demo engine (DemoTransport engine_pid 0x41): the same
// monitors counted from engine start, EVAP switched off on every drive.
function cycleRows(): CycleMonitorRow[] {
  const s = simulate(car.now());
  const byteC = 0xe1;
  let byteD = s.phase === "off" || s.phase === "crank" ? 0xe1 : car.incompleteMonitors(s.runTime) & 0xe1;
  // Before the first clearing EGR/VVT never finishes, on this drive neither.
  if (!car.cleared) byteD |= 0x80;
  const out: CycleMonitorRow[] = [];
  for (const m of MONITORS_B) out.push({ name: L(m.de, m.en), enabled: true, complete: true });
  for (const m of MONITORS_C) {
    if (0xe5 & m.mask) out.push({ name: L(m.de, m.en), enabled: (byteC & m.mask) !== 0, complete: (byteC & m.mask) !== 0 && (byteD & m.mask) === 0 });
  }
  return out;
}

function readiness(): { names: string[]; ready: boolean[] } {
  const b = MONITORS_B;
  const c = MONITORS_C;
  const byteB = 0x07;
  const byteC = 0xe5;
  const byteD = car.readinessD();
  const names: string[] = [];
  const ready: boolean[] = [];
  for (const m of b) {
    if (byteB & m.mask) {
      names.push(L(m.de, m.en));
      ready.push((byteB & (m.mask << 4)) === 0);
    }
  }
  for (const m of c) {
    if (byteC & m.mask) {
      names.push(L(m.de, m.en));
      ready.push((byteD & m.mask) === 0);
    }
  }
  return { names, ready };
}

export function statusRow(): StatusRow {
  const stored = car.storedCodes();
  const r = readiness();
  return {
    valid: true,
    mil: stored.length > 0,
    faultCount: stored.length,
    monitorNames: r.names,
    monitorReady: r.ready,
  };
}

export function faultRows(): FaultRow[] {
  const rows: FaultRow[] = [];
  const add = (code: string, de: string, en: string, stored: boolean) => {
    if (rows.some((r) => r.code === code)) return;
    rows.push({
      code,
      kind: L(de, en),
      text: describeDtc(code),
      throttleRelated: false,
      stored,
      permanent: de === "dauerhaft",
      ecu: engineEcu(),
    });
  };
  for (const code of car.storedCodes()) add(code, "gespeichert", "stored", true);
  for (const code of car.pendingCodes()) add(code, "sporadisch", "intermittent", false);
  for (const code of car.permanentCodes()) add(code, "dauerhaft", "permanent", false);
  return rows;
}

function sampleRows(sample: Sample, keys: number[], t0: number): LiveRow[] {
  const out: LiveRow[] = [];
  for (const key of keys) {
    const row = liveRow(key, sample, car, t0, appSeconds());
    if (row) out.push(row);
  }
  return out;
}

const FREEZE_KEYS = [0x03, 0x04, 0x05, 0x06, 0x07, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f, 0x10, 0x11];

export function freezeFrames(): FreezeFrameRow[] {
  const frames: FreezeFrameRow[] = [];
  for (const frame of [0, 1]) {
    const f = car.freezeFrame(frame);
    if (!f) continue;
    frames.push({ frame, dtc: f.code, ecu: engineEcu(), values: sampleRows(f.sample, FREEZE_KEYS, car.now()) });
  }
  return frames;
}

export function readLive(key: number): LiveRow | null {
  const t0 = car.now();
  return liveRow(key, simulate(t0), car, t0, appSeconds());
}

export function refreshStatusAndFaults(): void {
  emit("busy", { active: true });
  emit("status", { row: statusRow() });
  const rows = faultRows();
  emit("faults", { rows });
  link.knownFaults = rows.filter((r) => !r.permanent).map((r) => r.code);
  link.lastFaultLook = performance.now();
  log(rows.length === 0 ? t(W, "Fehlerspeicher gelesen: kein Eintrag.") : t(W, "Fehlerspeicher gelesen: %1 Einträge.", rows.length));
  emit("supported_pids", { pids: SUPPORTED_PIDS });
  emit("readiness_detail", { cycle: SUPPORTED_PIDS.includes(0x41) ? cycleRows() : [], ...driveCycleHelp() });
  emit("busy", { active: false });
}

async function connectDemo(): Promise<void> {
  if (link.connected) closeLink(false);
  const attempt = ++link.attempt;
  emit("busy", { active: true });
  log("ATZ");
  await wait(250);
  log(ADAPTER_VERSION);
  log("ATE0 ATL0 ATS1 ATH0 ATSP6");
  await wait(350);
  log(`0100: ${PROTOCOL_TEXT}`);
  await wait(250);
  if (attempt !== link.attempt) {
    // Cancelled in the meantime.
    emit("busy", { active: false });
    return;
  }
  car.restart();
  link.connected = true;
  emit("connected", { adapter: ADAPTER_VERSION, transport: L("Demo-Fahrzeug (eingebaut)", "Demo vehicle (built-in)"), protocol: PROTOCOL_TEXT, rawCan: false, stnBuses: [] });
  emit("busy", { active: false });
  refreshStatusAndFaults();
}

// A failed attempt, with the checklist of the connection assistant built
// from what the attempt would have found out in a browser.
async function noHardware(error: string, facts?: ConnectFacts): Promise<void> {
  const attempt = ++link.attempt;
  await busy(() => wait(900));
  if (attempt !== link.attempt) return;
  emit("failed", facts ? { error, help: connectHelp(facts) } : { error });
}

export function stopLiveLoop(silent = false, tell = true): void {
  link.customKeys = [];
  if (link.liveTimer) {
    clearInterval(link.liveTimer);
    link.liveTimer = 0;
    if (tell) emit("live_state", { running: false, run: link.liveRun });
    if (!silent) log(t(W, "Messung gestoppt."));
  }
}

function closeLink(notify = true): void {
  link.attempt++;
  // "closed" tells the pages, like Worker::end_live.
  stopLiveLoop(true, !notify);
  if (link.recording) {
    emit("recording_state", { active: false, path: link.recording, exchanges: link.exchanges, error: "" });
    link.recording = "";
  }
  link.connected = false;
  if (notify) emit("closed", {});
}

// Hook for the manufacturer values: the live loop gives them every other
// tick, like Worker::pollTick. Set by the module that implements read_custom.
export let customTick: ((keys: number[]) => void) | null = null;
export function setCustomTick(fn: (keys: number[]) => void): void {
  customTick = fn;
}

// Every 30 seconds one tick asks for new pending codes, like
// Worker::look_for_new_faults.
function lookForNewFaults(): boolean {
  if (!link.watchFaults || !link.watchAllowed || (link.watchStarted && performance.now() - link.lastFaultLook < 30_000)) return false;
  link.lastFaultLook = performance.now();
  const fresh = car.pendingCodes().filter((code) => !link.knownFaults.includes(code));
  link.knownFaults.push(...fresh);
  const before = !link.watchStarted;
  link.watchStarted = true;
  if (fresh.length === 0) return true;
  const rows = fresh.map((code) => ({
    code,
    kind: L("sporadisch", "intermittent"),
    text: describeDtc(code),
    throttleRelated: false,
    stored: false,
    permanent: false,
    ecu: engineEcu(),
  }));
  if (before) {
    emit("new_faults", { rows, before });
    return true;
  }
  for (const row of rows) log(`${L("Neuer Fehlercode", "New fault code")}: ${row.code}, ${row.text}`);
  emit("status", { row: statusRow() });
  emit("new_faults", { rows });
  return true;
}

function pollTick(): void {
  if (!link.connected || lookForNewFaults()) return;
  if (link.customKeys.length > 0) {
    link.customTurn = !link.customTurn;
    if (link.customTurn || link.livePids.length === 0) {
      customTick?.(link.customKeys);
      return;
    }
  }
  if (link.livePids.length === 0) return;
  const t0 = car.now();
  const sample = simulate(t0);
  const asked: number[] = [];
  const rows: LiveRow[] = [];
  for (let i = 0; i < 6 && i < link.livePids.length; i++) {
    const pid = link.livePids[link.liveIndex % link.livePids.length]!;
    link.liveIndex = (link.liveIndex + 1) % link.livePids.length;
    asked.push(pid);
    // A PID answers with all its values (0x01 lamp and count, 0x14 voltage and trim).
    const keys = pid > 0xff ? [pid] : keysOfPid(pid);
    for (const key of keys) {
      const row = liveRow(key, sample, car, t0, appSeconds());
      if (row) rows.push(row);
    }
    if (link.recording) link.exchanges++;
  }
  emit("live_values", { rows });
  // The worker logs each request of a tick with its answer when the raw log
  // is on (Elm327::request); the log panel and its cost are part of a live
  // session in the app, so the preview sends the same number of lines.
  if (link.logRaw) {
    const mode01 = asked.filter((pid) => pid <= 0xff).map((pid) => pid.toString(16).toUpperCase().padStart(2, "0"));
    if (mode01.length > 0) log(`  > 01${mode01.join("")}   ->   7E8 10 ${(2 + mode01.length * 3).toString(16).toUpperCase().padStart(2, "0")} 41 ${mode01.join(" 00 ")} 00 | `);
  }
}

export function startLoop(): void {
  if (link.liveTimer) clearInterval(link.liveTimer);
  // The browser cannot keep up with 50 events a second for long; 40 ms is
  // close to what a quick adapter delivers.
  link.liveTimer = setInterval(pollTick, Math.max(40, link.pollIntervalMs));
}

function rawReply(command: string): string {
  const c = command.replace(/\s+/g, "").toUpperCase();
  const s = simulate(car.now());
  const hex = (v: number, digits = 2) => Math.max(0, Math.round(v)).toString(16).toUpperCase().padStart(digits, "0");
  const pair = (v: number) => {
    const h = hex(v, 4);
    return `${h.slice(0, 2)} ${h.slice(2)}`;
  };
  if (c === "ATZ") return ADAPTER_VERSION;
  if (c === "ATI") return ADAPTER_VERSION;
  if (c === "AT@1") return "OBDII to RS232 Interpreter";
  if (c === "ATRV") return `${s.battery.toFixed(1)}V`;
  if (c === "ATDP") return PROTOCOL_TEXT;
  if (c === "ATDPN") return "A6";
  // The program itself has the whole list (caruspex_link::guard).
  if (c === "ATCAF0" || c.startsWith("ATPP2") || c.startsWith("ATWM"))
    return L(
      "Nicht gesendet: Dieser Adapterbefehl ist hier nicht erlaubt.",
      "Not sent: this adapter command is not allowed here.",
    );
  if (c.startsWith("AT")) return "OK";
  if (/^(04|14)/.test(c))
    return L(
      "Nicht gesendet: Damit würdest du den Fehlerspeicher löschen. Dafür gibt es die Seite \"Fehlerspeicher\", die vorher nachfragt.",
      "Not sent: this would clear the fault memory. The page \"Fault memory\" does that and asks first.",
    );
  if (/^[0-9A-F]{2,}$/.test(c) && !/^(0[1-35-79A]|1[237-9A]|2[12]|3E|100[13]$)/.test(c))
    return L(
      `Nicht gesendet: Der Dienst ${c.slice(0, 2)} steht nicht auf der Liste der Anfragen, die nur lesen.`,
      `Not sent: service ${c.slice(0, 2)} is not on the list of requests that only read.`,
    );
  if (c === "0100") return "41 00 BE 3F A8 13";
  if (c === "0105") return `41 05 ${hex(s.coolant + 40)}`;
  if (c === "010C") return `41 0C ${pair(s.rpm * 4)}`;
  if (c === "010D") return `41 0D ${hex(s.speed)}`;
  if (c === "0142") return `41 42 ${pair((s.battery - 0.25) * 1000)}`;
  if (c === "03") return car.storedCodes().length === 2 ? "43 02 01 71 04 20" : "43 00";
  if (c === "07") return car.pendingCodes().length > 0 ? "47 01 03 00" : "47 00";
  if (c === "0902") return "49 02 01 59 43 58 44 45 31 35 43 37 4D 43 30 34 38 32 31 37";
  if (/^[0-9A-F]+$/.test(c)) return "NO DATA";
  return "?";
}

export const sessionHandlers: PartialHandlers = {
  list_serial_ports: () => [],
  list_j2534_devices: () => [],
  list_can_vendor_channels: () => [],
  open_demo: () => {
    void connectDemo();
  },
  open_serial: ({ device }) => {
    void noHardware(
      device === ""
        ? t(W, "Kein Anschluss gefunden. Steckt der Adapter am Rechner, und ist ein Bluetooth-Adapter gekoppelt?")
        : t(W, "An keinem Anschluss hat ein ELM327 geantwortet. Zündung an und Adapter richtig eingesteckt?"),
      device === ""
        ? { kind: "usb", portsFound: 0 }
        : { kind: "usb", portOpened: true, adapterAnswered: false, baudsTried: [38400, 9600, 115200, 500000] },
    );
  },
  open_tcp: ({ host, port }) => {
    void noHardware(L(`Keine Verbindung zu ${host}:${port}`, `Cannot connect to ${host}:${port}`), { kind: "wifi", portOpened: false });
  },
  open_enet: ({ host }) => {
    if (host === "") log(t(W, "Suche das Auto im Netzwerk (ENET und DoIP) ..."));
    void noHardware(L("Kein Fahrzeug im Netzwerk gefunden.", "No vehicle found on the network."), { kind: "network", portOpened: false });
  },
  open_dcan: () => {
    void noHardware(
      L(
        "Kein K+DCAN-Kabel gefunden. Steckt es am USB-Anschluss, und ist sein Treiber installiert?",
        "No K+DCAN cable found. Is it plugged into the USB port, and is its driver installed?",
      ),
      { kind: "usb", portsFound: 0 },
    );
  },
  open_can: ({ spec }) => {
    const rate = Number(spec.split("@").pop()) || 500000;
    void noHardware(L(`CAN-Schnittstelle ${spec} lässt sich nicht öffnen.`, `Cannot open the CAN interface ${spec}.`), {
      kind: "can",
      portOpened: false,
      canBitRate: rate,
    });
  },
  scan_ble: async ({ milliseconds }) => {
    await busy(() => wait(Math.min(milliseconds, 2500)));
    emit("ble_scan_finished", { devices: [], error: L("Bluetooth ist im Browser nicht verfügbar.", "Bluetooth is not available in the browser.") });
  },
  bluetooth_access: () => ({ available: true, needsPermission: false, granted: true, enabled: true, locationNeeded: false }),
  request_bluetooth_access: () => ({ available: true, needsPermission: false, granted: true, enabled: true, locationNeeded: false }),
  open_ble: () => {
    log(t(W, "Suche Bluetooth-Adapter ..."));
    void noHardware(L("Kein Bluetooth-Adapter gefunden.", "No Bluetooth adapter found."), { kind: "bluetooth", deviceFound: false });
  },
  open_replay: ({ path }) => {
    void noHardware(t(W, "Aufnahme lässt sich nicht öffnen: %1", path));
  },
  close_adapter: () => closeLink(true),
  start_recording: ({ path }) => {
    if (!link.connected) {
      emit("recording_state", { active: false, path, exchanges: 0, error: t(W, "Erst verbinden, dann aufzeichnen.") });
      return;
    }
    link.recording = path;
    link.exchanges = 0;
    emit("recording_state", { active: true, path, exchanges: 0, error: "" });
  },
  stop_recording: () => {
    const path = link.recording;
    link.recording = "";
    emit("recording_state", { active: false, path, exchanges: link.exchanges, error: "" });
  },
  // The demo answer of "Mitschnitt teilen": what the backend makes of a
  // short demo session.
  share_recording: () => {
    const lines = [
      '{"format":"caruspex-recording","version":1,"created":"2026-11-17","adapter":"ELM327 v1.5"}',
      '{"t":0.512,"dir":"tx","data":"0902\\r"}',
      '{"t":0.538,"dir":"rx","data":"014\\r0:490201575657\\r1:5A5A5A314B5A36\\r2:57303030303030\\r\\r>"}',
      '{"t":0.610,"dir":"tx","data":"03\\r"}',
      '{"t":0.655,"dir":"rx","data":"43020171030000\\r\\r>"}',
    ];
    return {
      file: `${lines.join("\n")}\n`,
      preview: {
        durationSeconds: 0.7,
        exchanges: 2,
        adapter: "ELM327 v1.5",
        protocol: PROTOCOL_TEXT,
        created: "2026-11-17",
        vins: ["WVWZZZ1KZ6W000000"],
        vinPlaces: 1,
        hiddenDigits: 6,
        transportRemoved: true,
        requests: [
          { kind: L("Fahrzeugdaten (VIN, Software) (09)", "Vehicle data (VIN, software) (09)"), count: 1 },
          { kind: L("Fehlerspeicher (OBD) (03)", "Fault memory (OBD) (03)"), count: 1 },
        ],
        sample: lines,
        bytes: lines.join("\n").length + 1,
      },
    };
  },
  read_faults: () => {
    if (link.connected) refreshStatusAndFaults();
  },
  clear_faults: async () => {
    if (!link.connected) return;
    await busy(async () => {
      await wait(600);
      car.clear();
      log(t(W, "Fehlerspeicher gelöscht."));
    });
    refreshStatusAndFaults();
  },
  read_details: async () => {
    if (!link.connected) return;
    await busy(async () => {
      await wait(300);
      const frames = freezeFrames();
      emit("vehicle_info", {
        vin: DEMO_VIN,
        freezeCode: frames[0]?.dtc ?? "",
        freezeRows: frames[0]?.values ?? [],
      });
      emit("freeze_frames", { frames });
      for (const pid of [0x05, 0x2f, 0x42, 0xa6]) {
        const row = readLive(pid);
        if (row) emit("live_values", { rows: [row] });
      }
    });
  },
  start_live: ({ pids, timing, run }) => {
    if (run !== undefined) link.liveRun = run;
    link.watchAllowed = !timing;
    link.livePids = pids;
    if (!link.connected || pids.length === 0) return;
    link.liveIndex = 0;
    startLoop();
    emit("live_state", { running: true, run: link.liveRun });
    log(t(W, "Messung gestartet, %1 Werte im Umlauf.", pids.length));
  },
  stop_live: ({ run }) => {
    if (run !== undefined) link.liveRun = run;
    stopLiveLoop();
  },
  send_raw: async ({ command }) => {
    await wait(120);
    emit("raw_reply", { reply: link.connected ? rawReply(command) : t(W, "(keine Antwort)") });
  },
  bruteforce_clear: async ({ attempts }) => {
    if (!link.connected) {
      emit("clear_progress", { line: t(W, "Nicht verbunden.") });
      emit("clear_finished", { everythingGone: false, remaining: 0 });
      return;
    }
    await busy(async () => {
      for (let attempt = 1; attempt <= attempts; attempt++) {
        emit("clear_progress", { line: t(W, "Versuch %1 von %2 ...", attempt, attempts) });
        await wait(700);
        car.clear();
        // Permanent codes stay until their monitor passes, so the demo
        // memory is never fully empty right after clearing.
        const remaining = faultRows().length;
        if (remaining === 0) {
          emit("clear_progress", { line: t(W, " Speicher ist leer.") });
          emit("clear_finished", { everythingGone: true, remaining: 0 });
          return;
        }
        emit("clear_progress", { line: t(W, " noch %1 Einträge", remaining) });
        if (attempt === attempts) {
          emit("clear_finished", { everythingGone: false, remaining });
        }
      }
    });
    refreshStatusAndFaults();
  },
  cancel_scan: () => {
    link.cancel = true;
  },
};

// Used by the settings handler: the poll interval takes effect at once.
export function applyPollInterval(ms: number): void {
  link.pollIntervalMs = ms;
  if (link.liveTimer) startLoop();
}


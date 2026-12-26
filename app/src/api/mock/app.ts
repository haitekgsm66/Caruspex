// App level commands for the browser preview: settings and the garage live
// in localStorage, files go through the browser's download and file picker.
import type { AppSettings, FileFilter, GarageCar, OpenedTextFile, ProblemReports } from "../types";
import { DEFAULT_SETTINGS } from "../types";
import { setCoreLanguage } from "./core";
import { applyPollInterval } from "./session";
import { emit, link, type PartialHandlers } from "./runtime";

const SETTINGS_KEY = "caruspex.settings";
const GARAGE_KEY = "caruspex.garage";

function readJson<T>(key: string, fallback: T): T {
  try {
    const text = localStorage.getItem(key);
    return text ? (JSON.parse(text) as T) : fallback;
  } catch {
    return fallback;
  }
}

function writeJson(key: string, value: unknown): void {
  try {
    localStorage.setItem(key, JSON.stringify(value));
  } catch {
    // Private windows may refuse storage; the preview still works.
  }
}

function download(name: string, content: string | Blob, type = "text/plain"): void {
  const blob = content instanceof Blob ? content : new Blob([content], { type });
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  document.body.appendChild(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 2000);
}

// Files picked through pick_open_path, by the name it returned.
const picked = new Map<string, File>();

function pickFile(filters: FileFilter[]): Promise<File | null> {
  return new Promise((resolve) => {
    const input = document.createElement("input");
    input.type = "file";
    input.accept = filters.flatMap((f) => f.extensions.map((e) => `.${e}`)).join(",");
    input.onchange = () => resolve(input.files?.[0] ?? null);
    input.addEventListener("cancel", () => resolve(null));
    input.click();
  });
}

// Prints an HTML document through a hidden frame; the browser offers
// "save as PDF" there.
function printHtml(html: string): void {
  const frame = document.createElement("iframe");
  frame.style.position = "fixed";
  frame.style.width = "0";
  frame.style.height = "0";
  frame.style.border = "0";
  document.body.appendChild(frame);
  const doc = frame.contentDocument;
  if (!doc) return;
  doc.open();
  doc.write(html);
  doc.close();
  setTimeout(() => {
    frame.contentWindow?.focus();
    frame.contentWindow?.print();
    setTimeout(() => frame.remove(), 1000);
  }, 250);
}

const sentReports: ProblemReports["sent"] = [];
let carplayToolPath = "";
let carplayRunning = false;

export const appHandlers: PartialHandlers = {
  app_info: () => ({ version: "0.9.0", hasBle: true, platform: "browser", documentsDir: "~/Dokumente" }),
  set_language: async ({ code }) => {
    await setCoreLanguage(code);
  },
  // The browser has no window zoom to set; CSS zoom on the root does the same.
  set_zoom: ({ scale }) => {
    const root = document.getElementById("root");
    if (root) root.style.zoom = scale === 1 ? "" : String(scale);
  },
  // A browser has no such strips.
  set_system_bars: () => undefined,
  speak: () => false,
  stop_speaking: () => undefined,
  // ?update=1 in the address shows the update button and dialog.
  check_for_update: () =>
    new URLSearchParams(location.search).has("update")
      ? {
          version: "0.10.1",
          url: "https://github.com/SenseiIssei/Caruspex/releases/latest",
          notes: "**Neu**\n- Automatische Updates, signiert und geprüft\n- Kleinere Korrekturen",
          date: "2026-11-20T10:00:00Z",
          canInstall: true,
        }
      : null,
  // Pretends to download for two seconds; the browser preview cannot install.
  install_update: async () => {
    const total = 8 * 1024 * 1024;
    for (let i = 0; i <= 20; i++) {
      emit("update_progress", { received: (total * i) / 20, total });
      await new Promise((r) => setTimeout(r, 100));
    }
    return "page" as const;
  },
  open_url: ({ url }) => {
    window.open(url, "_blank", "noopener");
  },
  // Retrofit tool: the browser preview has no real tool, so it just plays
  // back a short sample run so the page can be tried.
  carplay_tool_pick: async () => {
    const file = await pickFile([{ name: "Programm", extensions: ["exe"] }]);
    carplayToolPath = file ? file.name : carplayToolPath;
    return file ? file.name : null;
  },
  carplay_tool_status: () => ({ path: carplayToolPath, present: !!carplayToolPath, running: carplayRunning }),
  carplay_tool_run: async ({ action }) => {
    if (!carplayToolPath) throw new Error("kein Werkzeug gewählt");
    if (carplayRunning) throw new Error("es läuft schon ein Vorgang");
    carplayRunning = true;
    const lines = [
      `> ${action} --yes`,
      "verbinde mit Einheit ...",
      "Einheit: NBT iDrive4, Software erkannt",
      action === "check" ? "CarPlay: nicht aktiv (installierbar)" : "schreibe Pakete ... fertig",
      "fertig.",
    ];
    for (const line of lines) {
      emit("carplay_line", { line, err: false });
      await new Promise((r) => setTimeout(r, 400));
    }
    carplayRunning = false;
    emit("carplay_done", { code: 0 });
  },
  carplay_tool_stop: () => {
    carplayRunning = false;
    emit("carplay_done", { code: null });
  },
  // A web page cannot open the settings of the system.
  open_system_settings: () => undefined,
  // ?receiver in the address: with somebody to send to.
  problem_draft: ({ input }) => {
    const { vin: _vin, failed: _failed, details, ...rest } = input;
    const known = Object.entries(rest).filter(([, value]) => value !== "" && value !== 0);
    const report = {
      format: "caruspex-report",
      version: 1,
      app: "0.9.0",
      system: "browser",
      ...Object.fromEntries(known),
      ...(details ? { details: details.split("\n") } : {}),
      trace: ["  > ATRV   ->   12.4V | ", "  > 0100   ->   SEARCHING... | UNABLE TO CONNECT | "],
    };
    return JSON.stringify(report, null, 2);
  },
  problem_send: async () => {
    await new Promise((r) => setTimeout(r, 600));
    sentReports.unshift({ number: "K7M4-2QX9", when: Math.floor(Date.now() / 1000), title: "The adapter does not answer." });
    return { state: "sent" as const, number: "K7M4-2QX9" };
  },
  problem_retry: () => undefined,
  problem_reports: () => ({ receiver: new URLSearchParams(location.search).has("receiver"), waiting: [], sent: [...sentReports] }),
  problem_forget: () => {
    sentReports.length = 0;
  },
  // ?crash in the address shows the crash dialog with a sample report.
  crash_report_pending: () =>
    new URLSearchParams(window.location.search).has("crash")
      ? {
          path: "crash-reports/crash-20261117-081500.txt",
          text: [
            "Caruspex 0.12.0",
            "System: windows x86_64",
            "Thread: caruspex-worker",
            "Where: app/src-tauri/src/worker.rs:1432:9",
            "Message: index out of bounds: the len is 3 but the index is 7, reply <hex>",
            "",
            "Call chain:",
            "   0: std::backtrace::Backtrace::force_capture",
            "   1: caruspex::worker::Worker::poll_tick",
          ].join("\n"),
        }
      : null,
  crash_report_done: () => undefined,
  load_settings: () => {
    const values = { ...DEFAULT_SETTINGS, ...readJson<Partial<AppSettings>>(SETTINGS_KEY, {}) };
    link.logRaw = values.logRaw;
    link.watchFaults = values.watchFaults;
    if (!values.watchFaults) link.watchStarted = false;
    return values;
  },
  save_settings: ({ values }) => {
    writeJson(SETTINGS_KEY, values);
    applyPollInterval(values.pollIntervalMs);
    link.logRaw = values.logRaw;
    link.watchFaults = values.watchFaults;
    if (!values.watchFaults) link.watchStarted = false;
  },
  // The browser preview has no log file.
  write_log: () => undefined,
  save_text_file: ({ suggestedName, content }) => {
    download(suggestedName, content);
    return suggestedName;
  },
  save_pdf: ({ html }) => {
    printHtml(html);
    return null;
  },
  open_text_file: async ({ filters }): Promise<OpenedTextFile | null> => {
    const file = await pickFile(filters);
    if (!file) return null;
    return { path: file.name, content: await file.text() };
  },
  pick_save_path: ({ suggestedName }) => `~/Dokumente/${suggestedName}`,
  pick_open_path: async ({ filters }) => {
    const file = await pickFile(filters);
    if (file) picked.set(file.name, file);
    return file ? file.name : null;
  },
  // A file picked in this session, or a URL of the preview server.
  read_model_file: async ({ path }) => {
    const file = picked.get(path);
    if (file) return file.arrayBuffer();
    const response = await fetch(path);
    if (!response.ok) throw new Error(`${path}: ${response.status}`);
    return response.arrayBuffer();
  },
  garage_load: () => readJson<GarageCar[]>(GARAGE_KEY, []),
  garage_save: ({ cars }) => writeJson(GARAGE_KEY, cars),
  // ?damaged in the address shows the notice on the garage page.
  garage_damaged: () => (new URLSearchParams(window.location.search).has("damaged") ? "Caruspex/garage.json.damaged" : null),
  garage_damaged_seen: () => undefined,
  // Everything is in localStorage here, which deleteAllData empties itself.
  delete_all_data: () => [],
};

// Lookups into the core data that the demo can answer: fault codes, zones,
// the PID table. Catalog and VIN lookups live in areas/knowledge.ts.
import { whatToDo } from "./advice";
import { lexicon, locateDtc, lookupDtc, genericCount } from "./dtc";
import { DEFAULT_LIVE_PIDS, pidTable } from "./pids";
import { L } from "./core";
import type { PartialHandlers } from "./runtime";

export const knowledgeHandlers: PartialHandlers = {
  // The preview has no key and no internet of its own: ?ai shows the chat, its
  // answers come from whoever serves the preview.
  ai_ready: () => new URLSearchParams(location.search).has("ai"),
  ai_set_key: ({ key }) => key === "" || key.startsWith("sk-ant-"),
  ai_request: async ({ body }) => {
    const answer = await fetch("/ai-preview", { method: "POST", body });
    return { status: answer.status, body: await answer.text() };
  },
  lookup_dtc: ({ code }) => lookupDtc(code),
  locate_dtc: ({ code }) => locateDtc(code),
  what_to_do: ({ input }) => whatToDo(input),
  dtc_lexicon: () => lexicon(),
  brand_families: () => [{ key: "", label: L("SAE/ISO (alle Marken)", "SAE/ISO (all brands)"), count: genericCount() }],
  brand_family: () => "",
  pid_table: () => pidTable(),
  default_live_pids: () => DEFAULT_LIVE_PIDS,
  pid_packs: () => [],
  obdb_packs: () => [],
  packs_for_car: () => [],
};

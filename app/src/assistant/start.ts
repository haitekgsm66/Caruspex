// Opens the assistant with a question. The conversations themselves are
// loaded when the first one starts.
import { call } from "../api";
import { translator } from "../i18n";
import { navigate } from "../shell/nav";
import { allFaults } from "../state/allFaults";
import { session } from "../state/session";
import { DPF_PIDS, isFilterCode, limitsFor, makerKeys } from "./dpf";
import { startTalk, type Talk } from "./talk";

const tr = translator("caruspex::Assistant");

async function meaningOf(code: string, brand: string) {
  return call("lookup_dtc", { code, brand }).catch(() => null);
}

// No guided measurement for this code yet: what the lexicon knows about it.
async function lexiconTalk(talk: Talk, code: string, brand: string): Promise<void> {
  const info = await meaningOf(code, brand);
  if (!info?.known) {
    talk.say(tr("Den Code %1 kenne ich nicht genau. Zeig ihn der Werkstatt.", code));
    return;
  }
  talk.say(tr("In deinem Auto steht der Code %1: %2.", code, info.text));
  talk.say(`${tr("Darfst du weiterfahren?")} ${info.advice}`);
  if (info.causes.length > 0) talk.say(tr("Häufige Ursachen:"), { lines: info.causes });
  if (info.checks.length > 0) talk.say(tr("Das kannst du selbst nachsehen:"), { lines: info.checks });
  talk.say(tr("Eine geführte Messung habe ich bisher nur für den Partikelfilter. Für diesen Code hilft dir die Werkstatt weiter."));
}

export function askAssistant(code: string): void {
  navigate("assistant");
  if (!isFilterCode(code)) {
    void startTalk((talk) => lexiconTalk(talk, code, session.get().identity?.codeBrand ?? ""));
    return;
  }
  void (async () => {
    const [{ dpfTalk }, { carSource, startReading, stopReading }] = await Promise.all([import("./dpfTalk"), import("./carSource")]);
    await startTalk(
      async (talk) => {
        const s = session.get();
        if (!s.connected) {
          talk.say(tr("Verbinde dich zuerst mit dem Auto, dann kann ich messen."), { page: { id: "connect", label: tr("Verbinden") } });
          return;
        }
        const brand = s.identity?.codeBrand ?? "";
        const generationId = s.identity?.generation?.id ?? null;
        const [info, packs] = await Promise.all([
          meaningOf(code, brand),
          generationId === null ? [] : call("obdb_packs", { generationId, year: s.identity?.year ?? 0 }).catch(() => []),
        ]);
        const maker = makerKeys(packs.flatMap((p) => p.values));
        const custom = [maker.pressure, maker.soot, maker.distance].flatMap((v) => (v ? [v.key] : []));
        const has = (pid: number) => s.supportedPids.length === 0 || s.supportedPids.includes(pid);
        const pids = DPF_PIDS.filter(has);
        // Listening starts before the first measurement, so a value the car
        // sends only now and then is there when it is needed.
        await startReading(pids, custom);
        await dpfTalk(talk, {
          code,
          meaning: info?.text ?? "",
          codes: [...new Set([code, ...allFaults(s).map((f) => f.code)])],
          car: s.identity?.title ?? "",
          limits: limitsFor(s.identity?.brand ?? brand),
          maker,
          supported: s.supportedPids,
        });
      },
      carSource(),
      false,
      stopReading,
    );
  })();
}

export function askForService(): void {
  void (async () => {
    const { serviceTalk } = await import("./serviceTalk");
    const { identity } = session.get();
    const g = identity?.generation;
    await startTalk((talk) => serviceTalk(talk, g ? { brand: g.brand, model: g.model, generation: g.generation, year: identity?.year ?? 0 } : null));
  })();
}

// A made up car, to see what the assistant does.
export function showExample(): void {
  void (async () => {
    const [{ dpfTalk }, { exampleCase, exampleSource }] = await Promise.all([import("./dpfTalk"), import("./example")]);
    const info = await meaningOf("P2463", "");
    await startTalk((talk) => dpfTalk(talk, exampleCase(info?.text ?? "", tr("Beispielauto"))), exampleSource(), true);
  })();
}

// What this program cannot do is said, not hidden.
export function askForTeaching(): void {
  void startTalk(async (talk) => {
    talk.say(tr("Teile anlernen, codieren und Schlüssel anmelden kann dieses Programm nicht. Das macht ein Fachbetrieb, oft auch aus der Ferne."));
    talk.say(tr("Notiere dafür Marke, Modell, Baujahr, das getauschte Teil und seine Teilenummer, dann geht es schneller."));
  });
}

// The conversation about a particulate filter fault: three measurements the
// assistant takes by itself while the user only handles key and pedal, then
// what they mean in plain words and a note for the workshop. It only reads.
import type { LiveRow } from "../api";
import { localeNumber, translator } from "../i18n";
import {
  COOLANT,
  holdsRegenerationBack,
  IDLE_RPM,
  isPressureSensorCode,
  judge,
  PRESSURE,
  REGENERATING,
  REV_RPM,
  RPM,
  toKpa,
  TRIGGER,
  WARM,
  type Limits,
  type MakerKeys,
  type Readings,
  type Verdict,
} from "./dpf";
import { whatsApp } from "./contact";
import { talkStore, type Choice, type Measured, type MeasureStep, type Talk } from "./talk";

const tr = translator("caruspex::Assistant");

export interface DpfCase {
  code: string;
  // What the lexicon says about the code.
  meaning: string;
  // Every code in the car.
  codes: readonly string[];
  car: string;
  limits: Limits;
  maker: MakerKeys;
  // PIDs the car says it has; empty when it did not say.
  supported: readonly number[];
}

type Latest = (key: number) => number | undefined;

const mbar = (kpa: number) => `${localeNumber(kpa * 10, Math.abs(kpa) < 1 ? 1 : 0)} mbar`;
const range = (r: readonly [number, number]) => tr("%1 bis %2 mbar", localeNumber(r[0] * 10), localeNumber(r[1] * 10));

const go = (label: string): Choice => ({ id: "go", label, primary: true });

export async function dpfTalk(talk: Talk, c: DpfCase): Promise<void> {
  const direct = c.supported.length === 0 || c.supported.includes(0x7a);
  const maker = direct ? undefined : c.maker.pressure;
  const pressure = maker?.key ?? PRESSURE;
  const convert = maker ? (row: LiveRow) => toKpa(row.value, maker.unit) : undefined;

  talk.say(tr("In deinem Auto steht der Code %1: %2.", c.code, c.meaning));

  // Another fault that has to go first.
  const back = c.codes.filter(holdsRegenerationBack);
  if (back.length > 0) {
    talk.say(
      tr("Dazu steht %1 im Speicher. So ein Fehler kann verhindern, dass der Filter sich freibrennt. Er gehört zuerst repariert, sonst kommt der Filterfehler wieder.", back.join(", ")),
      { tone: "warn" },
    );
  }

  if (!direct && !maker) {
    talk.say(
      tr("Dein Auto gibt den Druck am Partikelfilter nicht über die normale Diagnose heraus. Ohne diesen Wert kann ich die Ursache nicht eingrenzen, und raten will ich nicht."),
      { tone: "warn" },
    );
    note(talk, c, {}, null);
    return;
  }

  talk.say(
    tr("Ich finde mit drei kurzen Messungen heraus, wo es hakt. Die Werte lese ich selbst, du bedienst nur Schlüssel und Gaspedal. Stell das Auto draußen ab, Handbremse an, Gang raus oder Hebel auf P. Der Auspuff wird heiß: nicht über trockenem Gras parken."),
  );
  if ((await talk.ask([go(tr("Auto steht bereit")), { id: "no", label: tr("Lieber später") }])) === "no") {
    talk.say(tr("Kein Problem. Komm wieder, wenn das Auto draußen steht."));
    return;
  }

  const readings: Readings = {};
  const latest: { trigger?: number; soot?: number; km?: number } = {};
  // What the car says about soot comes along with every measurement.
  const collect = (get: Latest) => {
    latest.trigger = get(TRIGGER) ?? latest.trigger;
    if (c.maker.soot) latest.soot = get(c.maker.soot.key) ?? latest.soot;
    if (c.maker.distance) latest.km = get(c.maker.distance.key) ?? latest.km;
  };
  const show = (get: Latest): string => {
    collect(get);
    const parts: string[] = [];
    const rpm = get(RPM);
    if (rpm !== undefined) parts.push(tr("%1 U/min", localeNumber(rpm)));
    const p = get(pressure);
    const kpa = p === undefined ? undefined : maker ? toKpa(p, maker.unit) : p;
    if (kpa !== undefined) parts.push(mbar(kpa));
    const coolant = get(COOLANT);
    if (coolant !== undefined) parts.push(tr("Kühlwasser %1 °C", localeNumber(coolant)));
    return parts.join("  ·  ");
  };
  const skip = (label: string): Choice => ({ id: "skip", label });
  const regenerating = (get: Latest) => get(REGENERATING) === 1;
  const measure = (step: Pick<MeasureStep, "title" | "conditions" | "seconds" | "waiting"> & { skip: string }): Promise<Measured> =>
    talk.measure({ value: pressure, convert, working: tr("Ich messe, bitte so lassen ..."), show, stop: regenerating, ...step, skip: skip(step.skip) });

  // One measurement; false ends the conversation.
  const take = async (what: "zero" | "idle" | "rev", run: () => Promise<Measured>): Promise<boolean> => {
    const m = await run();
    if (m.kind === "value") readings[what] = m.value;
    if (m.kind === "lost") {
      talk.say(tr("Ich bekomme keine Werte mehr vom Auto. Prüfe die Verbindung und fang dann noch einmal an."), { tone: "warn" });
      return false;
    }
    if (m.kind === "stopped") {
      talk.say(
        tr("Der Filter brennt sich gerade selbst frei, das nennt sich Regeneration. Der Auspuff ist jetzt sehr heiß. Stell den Motor nicht ab, sondern fahr weiter, bis es fertig ist. Miss danach noch einmal, jetzt wären die Werte falsch."),
        { tone: "warn" },
      );
      return false;
    }
    return true;
  };

  talk.say(tr("Erste Messung: Zündung an, aber den Motor nicht starten. Läuft er schon, stell ihn ab und schalte die Zündung wieder ein."));
  if (
    !(await take("zero", () =>
      measure({
        title: tr("Drucksensor bei stehendem Motor"),
        conditions: [{ key: RPM, max: 50 }],
        seconds: 4,
        waiting: (get) => ((get(RPM) ?? 0) > 50 ? tr("Der Motor läuft noch.") : tr("Ich warte auf Werte vom Auto ...")),
        skip: tr("Geht nicht, weiter"),
      }),
    ))
  ) return;
  if (readings.zero !== undefined) {
    const off = Math.abs(readings.zero) > c.limits.zero;
    talk.say(
      off
        ? tr("Bei stehendem Motor müsste der Druck fast null sein, der Sensor zeigt aber %1. Damit kann ich den anderen Messungen nicht trauen.", mbar(readings.zero))
        : tr("Gut, bei stehendem Motor zeigt der Sensor %1, also fast null.", mbar(readings.zero)),
      { tone: off ? "bad" : "good" },
    );
    if (off) {
      await finish(talk, c, readings, latest);
      return;
    }
  }

  talk.say(tr("Zweite Messung: starte den Motor und lass ihn im Leerlauf laufen, kein Gas. Ist er kalt, dauert es, bis er warm ist. Ich warte und sage Bescheid."));
  if (
    !(await take("idle", () =>
      measure({
        title: tr("Leerlauf mit warmem Motor"),
        conditions: [{ key: RPM, min: IDLE_RPM[0], max: IDLE_RPM[1] }, { key: COOLANT, min: WARM }],
        seconds: 8,
        waiting: (get) => {
          const rpm = get(RPM);
          if (rpm === undefined) return tr("Ich warte auf Werte vom Auto ...");
          if (rpm < IDLE_RPM[0]) return tr("Starte jetzt den Motor.");
          const coolant = get(COOLANT);
          if (coolant !== undefined && coolant < WARM) return tr("Der Motor wird warm: %1 von %2 °C.", localeNumber(coolant), WARM);
          return rpm > IDLE_RPM[1] ? tr("Bitte kein Gas geben.") : tr("Ich warte auf Werte vom Auto ...");
        },
        skip: tr("Messung überspringen"),
      }),
    ))
  ) return;
  if (readings.idle !== undefined) talk.say(tr("Im Leerlauf sind es %1. Üblich sind grob %2.", mbar(readings.idle), range(c.limits.idle)));

  talk.say(tr("Letzte Messung: gib langsam Gas bis etwa 3000 U/min und halte die Drehzahl ein paar Sekunden. Der Gang bleibt draußen."));
  if (
    !(await take("rev", () =>
      measure({
        title: tr("Etwa 3000 U/min im Stand"),
        conditions: [{ key: RPM, min: REV_RPM[0], max: REV_RPM[1] }],
        seconds: 5,
        waiting: (get) => {
          const rpm = get(RPM);
          if (rpm === undefined) return tr("Ich warte auf Werte vom Auto ...");
          return rpm > REV_RPM[1] ? tr("Etwas weniger Gas.") : tr("Mehr Gas, bis etwa 3000 U/min.");
        },
        skip: tr("So hoch dreht er nicht"),
      }),
    ))
  ) return;
  if (readings.rev !== undefined) talk.say(tr("Danke, du kannst vom Gas. Bei etwa 3000 U/min sind es %1, üblich sind grob %2.", mbar(readings.rev), range(c.limits.rev)));

  await finish(talk, c, readings, latest);
}

async function finish(talk: Talk, c: DpfCase, readings: Readings, latest: { trigger?: number; soot?: number; km?: number }): Promise<void> {
  const all = { ...readings, trigger: latest.trigger };
  const verdict = judge(c.codes, all, c.limits);
  talk.say(causeText(verdict, c), { tone: verdict.cause === "normal" ? "good" : verdict.cause === "unknown" ? undefined : "bad" });
  talk.say(nextText(verdict));
  if (!c.limits.verified && verdict.cause !== "unknown") {
    talk.say(
      tr("Wichtig: die üblichen Werte sind allgemeine Richtwerte, nicht die deines Autos. Kauf wegen dieser Messung noch kein Teil, lass das Ergebnis erst bestätigen."),
      { tone: "warn", link: { url: c.limits.source, label: tr("Quelle der Richtwerte") } },
    );
  }
  note(talk, c, all, verdict, latest);
}

export function causeText(v: Verdict, c: Pick<DpfCase, "codes">): string {
  const sure = v.clear ? tr("Die Werte sind deutlich.") : tr("Das ist ein Hinweis, noch kein Beweis.");
  switch (v.cause) {
    case "sensor":
      return c.codes.some(isPressureSensorCode)
        ? tr("Such zuerst beim Drucksensor des Filters: Sensor, seine zwei Schläuche und der Stecker. Solange dafür ein Code gespeichert ist, sagt der gemessene Druck nichts Sicheres über den Filter.")
        : `${tr("Ergebnis: wahrscheinlich stimmt der Drucksensor nicht, oder sein Stecker oder Schlauch.")} ${sure}`;
    case "flat":
      return `${tr("Ergebnis: der Druck steigt mit der Drehzahl kaum an. Das passt zu einem abgerutschten, gerissenen oder verstopften Schlauch am Drucksensor oder zu einem beschädigten Filter, der die Abgase durchlässt.")} ${sure}`;
    case "soot":
      return `${tr("Ergebnis: der Filter ist voller Ruß und brennt sich nicht richtig frei.")} ${sure}`;
    case "ash":
      return `${tr("Ergebnis: der Druck ist zu hoch, obwohl das Auto wenig Ruß meldet. Das passt zu Asche, die sich nicht freibrennen lässt.")} ${sure}`;
    case "clogged":
      return `${tr("Ergebnis: der Filter lässt zu wenig durch, er ist verstopft. Ob mit Ruß oder mit Asche, verrät dein Auto mir nicht.")} ${sure}`;
    case "normal":
      return tr("Ergebnis: der Druck am Filter ist im Moment unauffällig. Der Filter ist also gerade nicht verstopft.");
    case "unknown":
      return tr("Ich habe zu wenig messen können, um die Ursache einzugrenzen.");
  }
}

export function nextText(v: Verdict): string {
  switch (v.cause) {
    case "sensor":
      return tr("Als Nächstes: bei kaltem, stehendem Motor die beiden Schläuche und den Stecker am Drucksensor ansehen. Sitzt alles fest und ist nichts gerissen, soll die Werkstatt den Sensor prüfen.");
    case "flat":
      return tr("Als Nächstes: bei kaltem Motor die beiden Schläuche am Drucksensor ansehen. Sind sie in Ordnung, muss die Werkstatt den Filter prüfen.");
    case "soot":
      return tr("Als Nächstes: herausfinden, warum er sich nicht freibrennt. Oft sind es viele kurze Fahrten oder ein anderer Fehler im Motor. Danach kann die Werkstatt entscheiden, ob eine Regeneration noch möglich ist.");
    case "ash":
      return tr("Als Nächstes: in der Werkstatt die Aschemenge auslesen lassen. Asche bekommt man nur durch Reinigen oder Tauschen des Filters weg.");
    case "clogged":
      return tr("Als Nächstes: in der Werkstatt Ruß- und Aschemenge auslesen lassen. Davon hängt ab, ob eine Regeneration reicht.");
    case "normal":
      return tr("Als Nächstes: nicht auf Verdacht den Filter tauschen. Kommt der Code wieder, miss gleich noch einmal, dann sieht man, ob der Druck nur zeitweise falsch ist.");
    case "unknown":
      return tr("Versuch es noch einmal mit warmem Motor, oder gib den Zettel unten der Werkstatt.");
  }
}

function note(talk: Talk, c: DpfCase, r: Readings, verdict: Verdict | null, more: { soot?: number; km?: number } = {}): void {
  const lines = [tr("Auto: %1", c.car || tr("unbekannt")), tr("Fehlercodes: %1", c.codes.join(", "))];
  if (r.zero !== undefined) lines.push(tr("Differenzdruck, Motor aus: %1", mbar(r.zero)));
  if (r.idle !== undefined) lines.push(tr("Differenzdruck, Leerlauf warm: %1", mbar(r.idle)));
  if (r.rev !== undefined) lines.push(tr("Differenzdruck, etwa 3000 U/min ohne Last: %1", mbar(r.rev)));
  if (r.trigger !== undefined) lines.push(tr("Beladung bis zur nächsten Regeneration: %1 %", localeNumber(r.trigger)));
  if (more.soot !== undefined) lines.push(tr("Rußmasse laut Steuergerät: %1 g", localeNumber(more.soot, 1)));
  if (more.km !== undefined) lines.push(tr("Seit der letzten Regeneration: %1 km", localeNumber(more.km)));
  if (verdict) lines.push(causeText(verdict, c));
  // The specialists get the readings along; those of the example are made up.
  const link = talkStore.get().example ? undefined : whatsApp(lines.slice(2).join("\n"));
  talk.say(tr("Zettel für die Werkstatt:"), { lines, note: true, link });
}

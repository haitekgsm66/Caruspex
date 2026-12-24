// Resetting the service reminder as a conversation: the instructions of the
// service page, one step at a time. Nothing is sent to the car.
import { translator } from "../i18n";
import { GUIDES, WORKSHOP_ONLY } from "../pages/service/guides";
import { marketText, nameText, noteText, stepText } from "../pages/service/labels";
import { forCar, type Car } from "../pages/service/match";
import type { Talk } from "./talk";

const tr = translator("caruspex::Assistant");

export async function serviceTalk(talk: Talk, car: Car | null): Promise<void> {
  const page = { id: "service" as const, label: tr("Zur Serviceseite") };
  talk.say(tr("Ich führe dich durch das Zurückstellen der Serviceanzeige. Du machst das mit den Tasten im Auto, ich schreibe nichts ins Auto. Ist der Ölwechsel oder die Inspektion wirklich gemacht?"));
  if ((await talk.ask([{ id: "yes", label: tr("Ja, ist gemacht"), primary: true }, { id: "no", label: tr("Nein, noch nicht") }])) === "no") {
    talk.say(tr("Dann lass die Anzeige stehen, sonst erinnert dich das Auto zu spät."));
    return;
  }
  if (!car) {
    talk.say(tr("Ich weiß noch nicht, welches Auto es ist. Verbinde dich mit dem Auto, oder such es auf der Serviceseite nach Marke und Modell."), { page });
    return;
  }
  const { guides, only } = forCar(GUIDES, WORKSHOP_ONLY, car);
  if (guides.length === 0) {
    talk.say(
      only.length > 0
        ? tr("Bei deinem Auto stellt laut Hersteller die Werkstatt die Anzeige zurück.")
        : tr("Für dein Auto habe ich keine Quelle mit allen Schritten. Schau in die Betriebsanleitung unter Service oder Ölwechsel."),
      { page },
    );
    return;
  }

  let found = guides[0]!;
  if (guides.length > 1) {
    talk.say(tr("Für dein Auto gibt es mehrere Wege. Welcher passt?"));
    const label = (i: number) => {
      const { entry } = guides[i]!;
      return [entry.way.look ? nameText(entry.way.look) : "", marketText(entry.market), entry.years.join(", ")].filter(Boolean).join(", ");
    };
    found = guides[Number(await talk.ask(guides.map((_, i) => ({ id: String(i), label: label(i) }))))]!;
  }
  const { entry, fit } = found;
  if (fit === "near") talk.say(tr("Meine Anleitung beschreibt ein anderes Baujahr dieses Modells. Passt etwas nicht, brich ab."), { tone: "warn" });
  if (entry.market !== "europe" && entry.market !== "world") {
    talk.say(tr("Die Anleitung stammt aus diesem Markt: %1. Die Tasten können bei dir anders sein.", marketText(entry.market)), { tone: "warn" });
  }
  // The first step may already hold a key, so all are shown before starting.
  const steps = entry.way.steps.map(stepText);
  talk.say(tr("Lies erst alle Schritte, manche müssen schnell aufeinander folgen:"), { lines: steps.map((s, i) => `${i + 1}. ${s}`) });
  const done = await talk.ask([
    { id: "yes", label: tr("Hat geklappt"), primary: true },
    { id: "slow", label: tr("Schritt für Schritt") },
    { id: "no", label: tr("Klappt nicht") },
  ]);
  if (done === "slow") {
    for (const [i, step] of steps.entries()) {
      talk.say(tr("Schritt %1 von %2: %3", i + 1, steps.length, step));
      const last = i === steps.length - 1;
      const answer = await talk.ask([{ id: "go", label: last ? tr("Hat geklappt") : tr("Weiter"), primary: true }, { id: "no", label: tr("Klappt nicht") }]);
      if (answer === "no") return failed(talk, entry.way.notes?.map(noteText) ?? [], page);
    }
  }
  if (done === "no") return failed(talk, entry.way.notes?.map(noteText) ?? [], page);
  talk.say(tr("Prima, dann ist die Anzeige zurückgestellt."), { tone: "good" });
}

function failed(talk: Talk, notes: readonly string[], page: { id: "service"; label: string }): void {
  talk.say(tr("Schalte die Zündung aus, warte kurz und versuch es von vorn. Klappt es wieder nicht, hat dein Auto wohl eine andere Anzeige."), { lines: notes, page });
}

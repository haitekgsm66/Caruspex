// The way to a person: WhatsApp of the publisher, with what is known about the
// car already written. The user sees the text there and sends it, or not.
import { WHATSAPP } from "../brand";
import { translator } from "../i18n";
import { allFaults } from "../state/allFaults";
import { session } from "../state/session";

const tr = translator("caruspex::Assistant");

const MOST_CODES = 10;
const MOST_LETTERS = 700;

// A frame number says whose car it is, and nobody here needs it.
export const withoutVin = (text: string): string => text.replace(/\b(?=[A-HJ-NPR-Z0-9]*\d)[A-HJ-NPR-Z0-9]{17}\b/gi, "[VIN]");

export function whatsApp(summary = ""): { url: string; label: string } {
  const s = session.get();
  const codes = [...new Set(allFaults(s).map((f) => f.code))].slice(0, MOST_CODES);
  const car = [s.identity?.title, s.identity?.year || ""].filter(Boolean).join(", ");
  const lines = [
    tr("Hallo, ich brauche Hilfe bei meinem Auto."),
    car && tr("Auto: %1", car),
    codes.length > 0 && tr("Fehlercodes: %1", codes.join(", ")),
    [...summary.trim()].slice(0, MOST_LETTERS).join(""),
  ].filter(Boolean);
  return { url: `${WHATSAPP.url}?text=${encodeURIComponent(withoutVin(lines.join("\n")))}`, label: tr("Per WhatsApp schreiben") };
}

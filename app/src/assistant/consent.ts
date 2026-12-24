// Before the first message goes out the user hears where it goes, once.
import { confirm } from "../components/Modal";
import { translator } from "../i18n";

const tr = translator("caruspex::Assistant");
const KEY = "caruspex.assistant.agreed";
let agreed = false;

export async function mayWrite(): Promise<boolean> {
  try {
    agreed ||= localStorage.getItem(KEY) === "1";
  } catch {
    // Without storage it is asked again after the next start.
  }
  if (agreed) return true;
  agreed = await confirm({
    icon: "info",
    title: tr("Mit der KI schreiben"),
    text: tr("Deine Nachrichten, das Automodell, Fehlercodes und Messwerte gehen über unseren Server an Anthropic in den USA, den Anbieter der KI. Die Fahrgestellnummer nicht. Schreib bitte keine Namen oder Adressen. Die KI kann sich irren: Lass wichtige Ergebnisse prüfen."),
    confirm: tr("Einverstanden"),
    cancel: tr("Abbrechen"),
  });
  try {
    if (agreed) localStorage.setItem(KEY, "1");
  } catch {
    // Asked again next time.
  }
  return agreed;
}

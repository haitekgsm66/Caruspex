// The brand this build carries, from brand.json in the root of the repository.
//
// The code, the crates and the translations keep the name of the project this
// one is based on, so its changes can still be merged. branded() puts the own
// name into every text on its way to the screen; the colours are in
// styles/brand.css and the pictures in resources/brand/.
import brand from "../../brand.json";

export const BRAND: Readonly<typeof brand> = brand;

// The ways to the publisher, as open_url takes them.
export const WEBSITE = { url: BRAND.website, label: new URL(BRAND.website).host };
export const WHATSAPP = { url: `https://wa.me/${BRAND.whatsapp.replace(/\D/g, "")}`, label: BRAND.whatsapp };

// The short interface of this brand: no introduction under the page titles, no
// line of glossary words, no explaining cards, and the pages marked "aside"
// only in the page search. false brings all of it back.
export const PLAIN = true;

// "Caruspex'in" takes other vowels after another name: "Cloud-Diag'ın". Only
// Turkish joins these endings with an apostrophe.
const TURKISH = /Caruspex(['’])(in|i|te)(?!\p{L})/gu;
const UPSTREAM_NAME = /Caruspex/g;
const UPSTREAM_MAIL = "dev@senseiissei.dev";

export function branded(text: string): string {
  if (!text.includes("Caruspex") && !text.includes(UPSTREAM_MAIL)) return text;
  return text
    .replace(TURKISH, (_, mark: string, end: keyof typeof BRAND.turkishEndings) => BRAND.name + mark + BRAND.turkishEndings[end])
    .replace(UPSTREAM_NAME, () => BRAND.name)
    .replaceAll(UPSTREAM_MAIL, () => BRAND.mail);
}

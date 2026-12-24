import { afterAll, describe, expect, it } from "vitest";
import { BRAND, branded, WEBSITE, WHATSAPP } from "./brand";
import { LANGUAGES, setLanguage, t } from "./i18n";

const MAIL_TEXT =
  "Schreib eine Mail an dev@senseiissei.dev oder melde dich auf GitHub, beides geht. Auf GitHub kann jeder mitlesen. Schick keine Fahrgestellnummer und keine anderen privaten Daten mit, wenn du das nicht möchtest.";

describe("brand", () => {
  afterAll(() => setLanguage("de"));

  it("replaces the name and the mail address, and nothing else", () => {
    expect(branded("Caruspex liest. Caruspex schreibt nicht.")).toBe(`${BRAND.name} liest. ${BRAND.name} schreibt nicht.`);
    expect(branded("caruspex.jsonl")).toBe("caruspex.jsonl");
  });

  it("gives the name its Turkish endings", () => {
    expect(branded("Caruspex'in ayarları, Caruspex'i, Caruspex'te")).toBe("Cloud-Diag'ın ayarları, Cloud-Diag'ı, Cloud-Diag'da");
    expect(branded("Caruspex's own")).toBe("Cloud-Diag's own");
  });

  it("shows the own name in every language", async () => {
    for (const { code } of LANGUAGES) {
      await setLanguage(code);
      const text = t("caruspex::MainWindow", "Caruspex bereit. Adapter einstecken, Zündung an, dann verbinden.");
      expect(text, code).toContain(BRAND.name);
      expect(text, code).not.toContain("Caruspex");
      expect(t("caruspex::SettingsPage", MAIL_TEXT), code).toContain(BRAND.mail);
    }
  });

  it("leaves what the user or the car supplied alone", () => {
    expect(t("caruspex::Test", "%1", "Caruspex")).toBe("Caruspex");
  });
});

it("the ways to the publisher are links open_url takes", () => {
  expect(WHATSAPP).toEqual({ url: "https://wa.me/491712235656", label: "+49 171 2235656" });
  expect(WEBSITE).toEqual({ url: "https://cloud-diag.de/", label: "cloud-diag.de" });
});

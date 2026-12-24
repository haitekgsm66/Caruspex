// Settings (SettingsPage.cpp). Every knob here actually has an effect;
// anything that only looks like a choice but doesn't reach anything does not
// belong on this page. Every change is applied at once, like the Qt
// "changed" signal, so nothing waits for a save button.
import { useEffect, useState, type ReactNode } from "react";
import { call } from "../api";
import type { AppSettings } from "../api";
import { DEFAULT_SETTINGS } from "../api";
import { CanCaution } from "../components/CanCaution";
import { confirm, Modal } from "../components/Modal";
import { Button, Card, Check, NumberInput, Page, PageHeader, Segmented, Select, TextInput } from "../components/ui";
import { LANGUAGES, t, translator } from "../i18n";
import { FONT_SCALES, setFontScale, setHighContrast } from "../lib/access";
import { isIos, isMobileApp } from "../lib/platform";
import { BRAND } from "../brand";
import { setAppearance, type Appearance } from "../lib/theme";
import { deleteAllData, restart } from "../state/deleteData";
import { useStore } from "../lib/store";
import { MyReports } from "../shell/ProblemDialog";
import { problemStore, reportProblem } from "../state/problem";
import { openSetup } from "../state/setup";
import { applySettings, setProMode, useProMode, useSettings } from "../state/session";
import "./SettingsPage.css";

const tr = translator("caruspex::SettingsPage");
// Texts that are new with the assistant and the accessibility settings.
const tu = translator("caruspex::Usability");
const td = translator("caruspex::DeleteData");
const tp = translator("caruspex::Problem");

// "Übersetzung verbessern": the guide for translators in the repository.
const TRANSLATING_URL = `${BRAND.repository}/blob/main/translations/TRANSLATING.md`;
// The project this one is based on. Its MIT licence asks that the notice stays.
const UPSTREAM = "Based on Caruspex, Copyright (c) 2026 SenseiIssei, MIT License (github.com/SenseiIssei/Caruspex)";
// The 3D car: CC BY 4.0 asks for the names and that it was changed.
const CAR_MODEL = "3D car: \"Car Concept\" by Eric Chadwick, Darmstadt Graphics Group GmbH, CC BY 4.0, modified; based on \"FREE Concept Car 004\" by Unity Fan (CC0)";
// "Frage oder Problem?": by mail or in public on GitHub. Nothing is filled in, so nothing private goes along unseen.
const MAIL_URL = `mailto:${BRAND.mail}`;
const ISSUES_URL = `${BRAND.repository}/issues/new/choose`;

function Group({ title, children, glow }: { title: string; children: ReactNode; glow?: boolean }) {
  return (
    <Card className={glow ? "settings-group glow" : "settings-group"} title={title}>
      <div className="form settings-form">{children}</div>
    </Card>
  );
}

function Row({ label, children }: { label: string; children: ReactNode }) {
  return (
    <>
      <label className="form-label">{label}</label>
      <div className="settings-control">{children}</div>
    </>
  );
}

function Hint({ children }: { children: ReactNode }) {
  return <div className="full hint settings-note">{children}</div>;
}

function Full({ children }: { children: ReactNode }) {
  return <div className="full">{children}</div>;
}

// A spin box for one setting. It keeps what is being typed until the value
// is inside the range, so "150" can be typed over "100" digit by digit;
// leaving the field clamps it, like QSpinBox.
function SettingNumber({
  value,
  min,
  max,
  step,
  suffix,
  onChange,
}: {
  value: number;
  min: number;
  max: number;
  step?: number;
  suffix?: string;
  onChange: (value: number) => void;
}) {
  const [draft, setDraft] = useState(value);
  useEffect(() => setDraft(value), [value]);
  return (
    <NumberInput
      value={draft}
      min={min}
      max={max}
      step={step}
      suffix={suffix}
      onChange={(v) => {
        setDraft(v);
        const rounded = Math.round(v);
        if (rounded >= min && rounded <= max && rounded !== value) onChange(rounded);
      }}
    />
  );
}

// The licence texts that ship inside the interface (app/scripts/copy-fonts.mjs
// puts them there), shown without a network. Loaded only when opened: the
// notices of all components are about half a megabyte.
const LICENCE_FILES = [
  "legal/LICENSE.txt",
  "legal/THIRD_PARTY_NOTICES.txt",
  "fonts/OFL.txt",
  "fonts/OFL-Inter.txt",
  "fonts/OFL-PlusJakartaSans.txt",
];

function LicencesDialog({ onClose }: { onClose: () => void }) {
  const [text, setText] = useState<string | null>(null);
  useEffect(() => {
    let alive = true;
    void Promise.all(
      LICENCE_FILES.map((file) =>
        fetch(`/${file}`)
          .then((r) => (r.ok ? r.text() : ""))
          .catch(() => "")
          .then((body) => `==== ${file.split("/").pop()} ====\n\n${body.trim()}\n`),
      ),
    ).then((parts) => alive && setText(parts.join("\n\n")));
    return () => {
      alive = false;
    };
  }, []);
  return (
    <Modal title={tr("Lizenzen")} icon="file" wide onClose={onClose}>
      <pre className="settings-licences" tabIndex={0}>
        {text ?? "..."}
      </pre>
    </Modal>
  );
}

export default function SettingsPage() {
  const values = useSettings();
  const pro = useProMode();
  // The path field reports on leaving it (editingFinished), not per key.
  const [logPath, setLogPath] = useState(values.logPath);
  useEffect(() => setLogPath(values.logPath), [values.logPath]);
  const [licencesOpen, setLicencesOpen] = useState(false);

  const change = (patch: Partial<AppSettings>) => {
    const next = { ...values, ...patch };
    // The look follows at once.
    if (patch.appearance !== undefined) setAppearance(next.appearance as Appearance);
    if (patch.highContrast !== undefined) setHighContrast(next.highContrast);
    if (patch.fontScale !== undefined) setFontScale(next.fontScale);
    void applySettings(next);
  };

  // The last port is no setting of this page; it stays, and so does the
  // mode and whether the assistant was shown.
  const reset = () => {
    const defaults = { ...DEFAULT_SETTINGS, lastPort: values.lastPort, proMode: values.proMode, setupDone: values.setupDone };
    setAppearance(defaults.appearance as Appearance);
    setHighContrast(defaults.highContrast);
    setFontScale(defaults.fontScale);
    void applySettings(defaults);
  };

  const deleteData = async () => {
    const ok = await confirm({
      title: td("Alle Daten löschen"),
      text: (
        <>
          <p>{td("Das löscht auf diesem Gerät die Garage mit allen Autos und ihrem Verlauf, die Einstellungen und die Problem-, Absturz- und Testberichte. Das lässt sich nicht rückgängig machen.")}</p>
          <p>{td("Am Auto ändert sich nichts.")}</p>
          <p>{td("Willst du die Garage behalten, sichere sie vorher auf der Seite Garage. Dateien, die du selbst gespeichert hast, bleiben: Berichte, Aufnahmen, Protokolle und Sicherungen.")}</p>
        </>
      ),
      confirm: td("Endgültig löschen"),
      cancel: t("caruspex::FaultsPage", "Abbrechen"),
      danger: true,
    });
    if (!ok) return;
    const left = await deleteAllData().catch((error: unknown) => [String(error)]);
    if (left.length > 0) {
      await confirm({
        title: td("Nicht alles ließ sich löschen"),
        text: <pre className="mono selectable ltr">{left.join("\n")}</pre>,
        confirm: td("Verstanden"),
        icon: "alert",
      });
    }
    restart();
  };

  const fontOptions = FONT_SCALES.map((p) => ({ value: p, label: p === 100 ? tu("Normal (100 %)") : `${p} %` }));

  const chooseLogPath = async () => {
    const path = await call("pick_save_path", {
      title: tr("Protokolldatei wählen"),
      suggestedName: values.logPath || "caruspex.log",
      filters: [{ name: tr("Protokolldatei (*.log *.txt)"), extensions: ["log", "txt"] }],
    });
    if (!path) return;
    setLogPath(path);
    change({ logPath: path });
  };

  const interval = values.pollIntervalMs;
  const pollHint =
    interval === 0
      ? tr("Null heißt: so schnell der Adapter mitkommt. Auf der K-Line ist das ohnehin durch das Protokoll begrenzt.")
      : tr(
          "Etwa %1 Abfragen je Sekunde. Ein sehr kleiner Wert schüttet die Oberfläche mit Signalen zu, ein großer lässt die Diagramme stocken.",
          Math.trunc(1000 / interval),
        );

  const receiver = useStore(problemStore, (s) => s.receiver);
  const baudOptions = [
    { value: 0, label: tr("Automatisch durchprobieren") },
    ...[9600, 19200, 38400, 57600, 115200, 230400, 500000].map((b) => ({ value: b, label: tr("%1 Baud", b) })),
  ];
  const orderOptions = [
    { value: "kline", label: tr("K-Line zuerst (A2 und ältere)") },
    { value: "can", label: tr("CAN zuerst (A4 B7 und neuere)") },
  ];
  const timingOptions = [
    { value: 0, label: tr("Standard (ATAT1)") },
    { value: 1, label: tr("Schneller bei OBDLink und anderen STN-Adaptern") },
    { value: 2, label: tr("Immer schneller (ATAT2)") },
  ];
  const ecuOptions = [
    { value: 0x01, label: tr("01  Motor") },
    { value: 0x02, label: tr("02  Getriebe") },
    { value: 0x03, label: tr("03  Bremsenelektronik (ABS)") },
    { value: 0x08, label: tr("08  Klimaanlage") },
    { value: 0x09, label: tr("09  Zentralelektrik") },
    { value: 0x15, label: tr("15  Airbag") },
    { value: 0x16, label: tr("16  Lenkradelektronik") },
    { value: 0x17, label: tr("17  Kombiinstrument") },
    { value: 0x25, label: tr("25  Wegfahrsperre") },
    { value: 0x46, label: tr("46  Komfortsystem") },
    { value: 0x56, label: tr("56  Radio") },
  ];
  // Every language under its own name, so anyone finds theirs.
  const languageOptions = [
    { value: "auto", label: tr("Wie das System") },
    ...LANGUAGES.map((l) => ({ value: l.code, label: l.nativeName })),
  ];
  const appearanceOptions = [
    { value: "auto", label: tr("Wie das System") },
    { value: "dark", label: tr("Dunkel") },
    { value: "light", label: tr("Hell") },
  ];

  // Values the lists do not know fall back to their first entry, like
  // findData() returning -1 in showValues().
  const pick = <T extends string | number>(options: { value: T }[], value: T): T =>
    options.some((o) => o.value === value) ? value : options[0]!.value;

  return (
    <Page className="settings-page">
      <PageHeader
        eyebrow={tr("PROGRAMM")}
        title={tr("Einstellungen")}
        subtitle={tr(
          "Alles wird sofort übernommen und beim nächsten Start wieder so geladen. Änderungen wirken auch während einer laufenden Messung.",
        )}
      />

      <Group title={tr("Bedienung")} glow>
        <Full>
          <Segmented
            value={pro ? "pro" : "beginner"}
            options={[
              { value: "beginner", label: tr("Einsteiger"), icon: "lightbulb" },
              { value: "pro", label: tr("Profi"), icon: "wrench" },
            ]}
            onChange={(v) => setProMode(v === "pro")}
          />
        </Full>
        <Hint>
          {pro
            ? tr(
                "Profis sehen alles: Live-Werte, Messungen, alle Steuergeräte, KKL, Anpassung und Stellglieder, Drosselklappe, Rohbefehle und Adressen.",
              )
            : tr(
                "Einsteiger sehen nur die Seiten für den Alltag. Live-Werte, Messungen, alle Steuergeräte, KKL, Anpassung, Drosselklappe, Rohbefehle und das Wissen kommen mit dem Profimodus.",
              )}
        </Hint>
        <Full>
          <Button icon="sparkles" onClick={() => openSetup()}>
            {tu("Einrichtungs-Assistent öffnen")}
          </Button>
        </Full>
        <Hint>{tu("Führt Schritt für Schritt vom Adapter bis zur ersten Verbindung, wie beim ersten Start.")}</Hint>
      </Group>

      <Group title={tu("Sehen und Bedienen")}>
        <Full>
          <Check checked={values.highContrast} onChange={(v) => change({ highContrast: v })}>
            {tu("Hoher Kontrast")}
          </Check>
        </Full>
        <Hint>{tu("Schwarzer oder weißer Grund, kräftige Ränder und Farben. Hilft bei schwachen Augen und in der Sonne.")}</Hint>
        <Row label={tu("Schriftgröße")}>
          <Select
            value={pick(fontOptions, values.fontScale)}
            options={fontOptions}
            onChange={(v) => change({ fontScale: v })}
            aria-label={tu("Schriftgröße")}
          />
        </Row>
        <Hint>
          {tu(
            "Vergrößert alles im Fenster, Schrift, Knöpfe und Diagramme. Jede Seite lässt sich mit der Tastatur bedienen: Tab springt weiter, Pfeiltasten wandern in der Seitenleiste und in Listen, Esc schließt Fenster.",
          )}
        </Hint>
      </Group>

      <Group title={tr("Verbindung")}>
        {/* A baud rate belongs to a COM port, and iOS has none. */}
        {isIos ? null : (
          <Row label={tr("Baudrate des Adapters")}>
            <Select value={pick(baudOptions, values.baudOverride)} options={baudOptions} onChange={(v) => change({ baudOverride: v })} />
          </Row>
        )}
        <Row label={tr("Reihenfolge der Protokolle")}>
          <Select value={pick(orderOptions, values.protocolOrder)} options={orderOptions} onChange={(v) => change({ protocolOrder: v })} />
        </Row>
        {values.protocolOrder === "can" ? <CanCaution /> : null}
        <Row label={tr("Geduld mit dem Adapter")}>
          <SettingNumber
            value={values.timeoutPercent}
            min={25}
            max={500}
            step={25}
            suffix={tr(" %").trim()}
            onChange={(v) => change({ timeoutPercent: v })}
          />
        </Row>
        <Row label={tr("Taktung")}>
          <Select
            value={pick(timingOptions, Math.min(2, Math.max(0, values.adaptiveTiming)))}
            options={timingOptions}
            onChange={(v) => change({ adaptiveTiming: v })}
          />
        </Row>
        <Hint>
          {tr(
            "Streckt oder kürzt jede Wartezeit. Ein träger Klon braucht mehr, ein gutes FTDI-Kabel kommt mit weniger aus. Die Abstufung bleibt erhalten: Löschen darf länger dauern als eine einzelne Abfrage.",
          )}
        </Hint>
        <Full>
          <Check checked={values.autoConnect} onChange={(v) => change({ autoConnect: v })}>
            {tr("Beim Start gleich mit dem zuletzt benutzten Anschluss verbinden")}
          </Check>
        </Full>
      </Group>

      <Group title={tr("Messwerte")}>
        <Row label={tr("Abstand zwischen zwei Abfragen")}>
          <SettingNumber
            value={values.pollIntervalMs}
            min={0}
            max={5000}
            step={10}
            suffix={tr(" ms").trim()}
            onChange={(v) => change({ pollIntervalMs: v })}
          />
        </Row>
        <Hint>{pollHint}</Hint>
        <Row label={tr("Zeitfenster der Diagramme")}>
          <SettingNumber
            value={values.chartWindowSeconds}
            min={10}
            max={3600}
            step={10}
            suffix={tr(" s").trim()}
            onChange={(v) => change({ chartWindowSeconds: v })}
          />
        </Row>
        <Full>
          <Check checked={values.watchFaults} onChange={(v) => change({ watchFaults: v })}>
            {tr("Während der Messung auf neue Fehlercodes achten")}
          </Check>
        </Full>
        <Hint>
          {tr(
            "Alle 30 Sekunden fragt Caruspex zwischen zwei Messwerten nach vorläufigen Fehlern. Kommt ein neuer Code dazu, meldet es ihn sofort, oft schon bevor die Motorkontrollleuchte angeht. Beim Messen der Beschleunigung ruht das.",
          )}
        </Hint>
      </Group>

      {pro ? (
        <Group title={tr("Herstellerwerte")}>
          <Full>
            <Check checked={values.extendedSessionValues} onChange={(v) => change({ extendedSessionValues: v })}>
              {tr("Erweiterte Diagnosesitzung für Herstellerwerte")}
            </Check>
          </Full>
          <Hint>
            {tr(
              "Manche Werte gibt das Motorsteuergerät nur in der erweiterten Diagnosesitzung heraus, etwa die gemessene Rußmasse und die Strecke seit der letzten Regeneration bei Dieseln aus dem VW-Konzern. Ist das an, schaltet Caruspex das Steuergerät dafür in diese Sitzung, solange solche Werte abgefragt werden, und danach zurück. Dabei wird nur gelesen, nie etwas geändert. Lehnt das Steuergerät ab, etwa während der Fahrt, steht der Grund am Wert.",
            )}
          </Hint>
        </Group>
      ) : null}

      <Group title={tr("Fehler löschen")}>
        <Row label={tr("Versuche beim hartnäckigen Löschen")}>
          <SettingNumber
            value={values.clearAttempts}
            min={1}
            max={20}
            onChange={(v) => change({ clearAttempts: v })}
          />
        </Row>
        <Hint>
          {tr(
            "Nach jedem Versuch wird nachgelesen. Bleibt ein Fehler stehen, liegt er meist noch an: dann hilft kein weiterer Versuch, sondern nur die Reparatur.",
          )}
        </Hint>
        <Full>
          <Check checked={values.confirmClear} onChange={(v) => change({ confirmClear: v })}>
            {tr("Vor dem Löschen nachfragen")}
          </Check>
        </Full>
      </Group>

      {pro && !isIos ? (
        <Group title={tr("K-Line und KKL-Kabel")}>
          <Row label={tr("Voreingestelltes Steuergerät")}>
            <Select value={pick(ecuOptions, values.kklEcuAddress)} options={ecuOptions} onChange={(v) => change({ kklEcuAddress: v })} />
          </Row>
          <Row label={tr("Nachfragetakt in der Grundeinstellung")}>
            <SettingNumber
              value={values.basicSettingIntervalMs}
              min={50}
              max={2000}
              step={10}
              suffix={tr(" ms").trim()}
              onChange={(v) => change({ basicSettingIntervalMs: v })}
            />
          </Row>
          <Hint>
            {tr(
              "Das Steuergerät fällt aus der Grundeinstellung, wenn länger als etwa eine Sekunde nichts kommt. Deutlich höher als 500 ms zu gehen ist riskant, während die Drosselklappe lernt.",
            )}
          </Hint>
        </Group>
      ) : null}

      <Group title={tr("Protokoll")}>
        <Full>
          <Check checked={values.logRaw} onChange={(v) => change({ logRaw: v })}>
            {tr("Rohkommunikation mitschreiben (jede Zeile hin und zurück)")}
          </Check>
        </Full>
        <Full>
          <Check checked={values.logToFile} onChange={(v) => change({ logToFile: v })}>
            {tr("Zusätzlich in eine Datei schreiben")}
          </Check>
        </Full>
        <Row label={tr("Datei")}>
          <div className="settings-path">
            <TextInput
              className="grow"
              value={logPath}
              onChange={setLogPath}
              onBlur={() => logPath.trim() !== values.logPath && change({ logPath: logPath.trim() })}
              onKeyDown={(e) => e.key === "Enter" && (e.target as HTMLInputElement).blur()}
              placeholder={tr("noch keine Datei gewählt")}
              disabled={!values.logToFile}
              spellCheck={false}
            />
            <Button onClick={() => void chooseLogPath()} disabled={!values.logToFile}>
              {tr("Wählen ...")}
            </Button>
          </div>
        </Row>
      </Group>

      <Group title={tr("Fenster und Sprache")}>
        {/* A phone has no window to move. */}
        {isMobileApp ? null : (
          <Full>
            <Check checked={values.rememberGeometry} onChange={(v) => change({ rememberGeometry: v })}>
              {tr("Größe und Position beim Beenden merken")}
            </Check>
          </Full>
        )}
        {/* On iOS the App Store brings the updates. */}
        {isIos ? null : (
          <>
            <Full>
              <Check checked={values.checkUpdates && values.updateChoiceMade} onChange={(v) => change({ checkUpdates: v, updateChoiceMade: true })}>
                {tr("Beim Start nach einer neuen Version suchen (fragt nur GitHub, sonst nichts)")}
              </Check>
            </Full>
            <Full>
              <Check
                checked={values.autoInstallUpdates}
                disabled={!values.checkUpdates}
                onChange={(v) => change({ autoInstallUpdates: v })}
              >
                {tr("Updates automatisch installieren")}
              </Check>
            </Full>
            <Hint>
              {tr(
                "Caruspex installiert nur Pakete, deren Signatur zum eingebauten Schlüssel passt. Ohne automatische Installation fragt es vorher.",
              )}
            </Hint>
          </>
        )}
        <Row label={tr("Sprache")}>
          <Select value={pick(languageOptions, values.language)} options={languageOptions} onChange={(v) => change({ language: v })} />
        </Row>
        <Row label={tr("Erscheinungsbild")}>
          <Select
            value={pick(appearanceOptions, values.appearance)}
            options={appearanceOptions}
            onChange={(v) => change({ appearance: v })}
          />
        </Row>
        <Hint>{tr("Sprache und Erscheinungsbild wechseln beim nächsten Start.")}</Hint>
        <Full>
          <Button icon="book" onClick={() => void call("open_url", { url: TRANSLATING_URL })}>
            {tr("Übersetzung verbessern")}
          </Button>
        </Full>
        <Hint>
          {tr(
            "Öffnet im Browser die Anleitung für Übersetzer auf GitHub: wie man einen Text verbessert oder eine Sprache ergänzt.",
          )}
        </Hint>
      </Group>

      <Group title={tp("Problem melden")}>
        <Hint>{tp("Klappt etwas nicht? Ein Klick genügt, der Bericht ist schon fertig.")}</Hint>
        <Full>
          <Button icon="message" onClick={() => reportProblem()}>
            {tp("Problem melden")}
          </Button>
        </Full>
        {receiver ? (
          <>
            <Full>
              <Check checked={values.autoReport} onChange={(v) => change({ autoReport: v, autoReportAsked: true })}>
                {tp("Probleme künftig von selbst anonym melden")}
              </Check>
            </Full>
            <Hint>{tp("Klappt etwas nicht, geht der Bericht ohne Nachfrage raus. Hier lässt sich das jederzeit abschalten.")}</Hint>
          </>
        ) : null}
        <Full>
          <MyReports />
        </Full>
      </Group>

      <Group title={tr("Frage oder Problem?")}>
        <Hint>
          {tr(
            "Schreib eine Mail an dev@senseiissei.dev oder melde dich auf GitHub, beides geht. Auf GitHub kann jeder mitlesen. Schick keine Fahrgestellnummer und keine anderen privaten Daten mit, wenn du das nicht möchtest.",
          )}
        </Hint>
        <Full>
          <div className="row wrap-row">
            <Button icon="help" onClick={() => void call("open_url", { url: MAIL_URL })}>
              {tr("Mail schreiben")}
            </Button>
            <Button icon="book" onClick={() => void call("open_url", { url: ISSUES_URL })}>
              {tr("Auf GitHub schreiben")}
            </Button>
          </div>
        </Full>
      </Group>

      <Group title={tr("Lizenzen und Datenquellen")}>
        <Hint>{UPSTREAM}</Hint>
        <Hint>{CAR_MODEL}</Hint>
        <Hint>
          {tr(
            "Die Herstellerwerte für viele Modelle stammen aus OBDb (github.com/OBDb) und stehen unter der Lizenz CC BY-SA 4.0 (Namensnennung, Weitergabe unter gleichen Bedingungen). Die umgewandelten Daten liegen mit Lizenz und Liste der Quellen im Ordner data/obdb des Quellcodes.",
          )}
        </Hint>
        <Hint>
          {tr(
            "Weitere Daten: CAN-Signale aus opendbc (comma.ai) und model3dbc, beide unter der MIT-Lizenz; Motorkennbuchstaben aus Wikipedia-Artikeln und ein Teil der Herstellerkennungen der FIN aus Wikibooks, beide unter CC BY-SA 4.0; Fahrzeugmaße aus Wikidata (CC0). Die Schriften JetBrains Mono, Inter und Plus Jakarta Sans stehen unter der SIL Open Font License 1.1.",
          )}
        </Hint>
        <Hint>
          {tr(
            "Namen von Fahrzeugherstellern, Modellen, Adaptern und Programmen sind Marken ihrer Inhaber und stehen hier nur, um zu sagen, womit Caruspex arbeitet. Caruspex ist ein unabhängiges Projekt und mit keinem dieser Hersteller verbunden.",
          )}
        </Hint>
        <Full>
          <Button icon="file" onClick={() => setLicencesOpen(true)}>
            {tr("Lizenzen der Bestandteile anzeigen")}
          </Button>
        </Full>
      </Group>

      <Group title={tr("Sicherheit und Haftung")}>
        <Hint>
          {tr(
            "Caruspex ist freie Software ohne jede Gewährleistung (siehe MIT-Lizenz). Die Nutzung geschieht auf eigene Gefahr.",
          )}
        </Hint>
        <Hint>
          {tr(
            "Nie während der Fahrt bedienen. Fehler löschen, Stellglieddiagnose und Grundeinstellungen nur im Stand mit angezogener Handbremse und nur an Fahrzeugen, an denen du arbeiten darfst.",
          )}
        </Hint>
        <Hint>
          {tr(
            "Caruspex ersetzt keine Werkstatt. Bremsen, Airbags, Lenkung und alles, was für die Sicherheit zählt, gehören in fachkundige Hände. Gelöschte Fehler und zurückgesetzte Bereitschaftstests können eine Abgas- oder Fahrzeugprüfung scheitern lassen.",
          )}
        </Hint>
      </Group>
      {licencesOpen ? <LicencesDialog onClose={() => setLicencesOpen(false)} /> : null}

      <div className="row wrap-row">
        <Button icon="refresh" onClick={reset}>
          {tr("Auf Vorgabe zurücksetzen")}
        </Button>
        <Button icon="file" onClick={() => void call("open_config_location")}>
          {tr("Ablageort öffnen")}
        </Button>
        <Button variant="danger" onClick={() => void deleteData()}>
          {td("Alle Daten löschen")}
        </Button>
      </div>
    </Page>
  );
}

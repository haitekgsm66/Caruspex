// Nachrüsten > CarPlay und Android Auto: a guide to the open projects that add
// Apple CarPlay or Android Auto (and the map in the cluster) to older Audi and
// BMW head units. Cloud-Diag reads nothing from the car here and installs
// nothing by itself: it shows which project fits the chosen unit, its licence
// and the steps, and opens the project's own release page. The project files
// are never carried inside Cloud-Diag, so every project keeps its own licence.
//
// To add a project Alp finds later, extend PROJECTS in carplay/catalog.ts.
import { useEffect, useRef, useState } from "react";
import { Button, Card, Note, Page, PageHeader, Pill, Segmented, Spinner, TextInput } from "../components/ui";
import { Icon } from "../components/Icon";
import { confirm } from "../components/Modal";
import { call, on } from "../api";
import { language, translator } from "../i18n";
import {
  type Brand,
  type CarPlayProject,
  type CarPlayTool,
  type CarPlayToolAction,
  gh,
  type Localized,
  projectsFor,
} from "./carplay/catalog";
import "./CarPlayPage.css";

const tr = translator("caruspex::CarPlayPage");

// The catalog carries German, English and Turkish directly: German for a
// German interface, Turkish for a Turkish one, English for every other
// language (and if a Turkish line is ever missing).
function loc(text: Localized): string {
  const lang = language();
  if (lang === "de") return text.de;
  if (lang === "tr" && text.tr) return text.tr;
  return text.en;
}

const open = (url: string) => void call("open_url", { url });

function Licence({ project }: { project: CarPlayProject }) {
  const personal = project.licence === "personal";
  return (
    <Pill tone={personal ? "var(--warn)" : "var(--ok)"} title={project.spdx}>
      {personal ? tr("Nur privat") : tr("Frei (quelloffen)")}
    </Pill>
  );
}

function Feature({ on, label }: { on: boolean; label: string }) {
  if (!on) return null;
  return (
    <span className="carplay-feature">
      <Icon name="check" size={14} /> {label}
    </span>
  );
}

type Line = { line: string; err: boolean };

// Runs a project's command-line tool from inside the page. Cloud-Diag never
// writes to the unit itself; it launches the third-party tool the user chose
// and shows its output here. Read-only actions run at once; actions that
// change the unit ask for a confirmation and a backup first.
function ToolRunner({ tool }: { tool: CarPlayTool }) {
  const [path, setPath] = useState("");
  const [present, setPresent] = useState(false);
  const [running, setRunning] = useState(false);
  const [host, setHost] = useState("");
  const [lines, setLines] = useState<Line[]>([]);
  const logRef = useRef<HTMLDivElement>(null);

  const refresh = () =>
    void call("carplay_tool_status").then((s) => {
      setPath(s.path);
      setPresent(s.present);
      setRunning(s.running);
    });

  useEffect(() => {
    refresh();
    const offLine = on("carplay_line", (p) => setLines((prev) => [...prev, p].slice(-500)));
    const offDone = on("carplay_done", (p) => {
      setRunning(false);
      setLines((prev) => [
        ...prev,
        { line: p.code === 0 ? tr("Fertig.") : p.code == null ? tr("Abgebrochen.") : tr("Beendet (Code %1)", String(p.code)), err: p.code !== 0 },
      ]);
    });
    return () => {
      offLine();
      offDone();
    };
  }, []);

  useEffect(() => {
    logRef.current?.scrollTo(0, logRef.current.scrollHeight);
  }, [lines]);

  const pick = () => void call("carplay_tool_pick").then(() => refresh());

  const run = async (a: CarPlayToolAction) => {
    if (a.write) {
      const ok = await confirm({
        title: tr("Vor dem Schreiben: Steuergerät sichern"),
        text: tr(
          "\"%1\" verändert das Gerät. Sichere vorher die Codierung und die Daten des Geräts; das Werkzeug sichert beim Installieren zwar die ersetzten Dateien, aber nicht alles. Fortfahren?",
          loc(a.label),
        ),
        confirm: loc(a.label),
        cancel: tr("Abbrechen"),
        danger: true,
        icon: "alert",
      });
      if (!ok) return;
    }
    setLines([]);
    setRunning(true);
    try {
      await call("carplay_tool_run", { action: a.action, host: tool.host ? host : null });
    } catch (e) {
      setRunning(false);
      setLines([{ line: String(e), err: true }]);
    }
  };

  const stop = () => void call("carplay_tool_stop");

  return (
    <div className="carplay-runner">
      <div className="carplay-runner-head">
        <Icon name="play" size={15} />
        <strong className="grow">{tr("Von hier installieren")}</strong>
      </div>
      <div className="subtle">
        {tr("Cloud-Diag startet das Werkzeug \"%1\" und zeigt seine Ausgabe hier; es öffnet sich kein zweites Fenster.", tool.name)}
      </div>

      <div className="carplay-runner-tool">
        {present ? (
          <span className="carplay-feature">
            <Icon name="check" size={14} /> {path}
          </span>
        ) : (
          <span className="hint">{tr("Kein Werkzeug gewählt.")}</span>
        )}
        <div className="carplay-runner-pick">
          <Button variant="ghost" small icon="file" onClick={pick}>
            {present ? tr("Werkzeug ändern") : tr("Werkzeug wählen")}
          </Button>
          <Button variant="ghost" small icon="globe" onClick={() => open(gh(tool.repo))}>
            {tr("Seite des Werkzeugs")}
          </Button>
        </div>
      </div>

      {tool.host ? (
        <label className="carplay-runner-host">
          {tr("Adresse (ENET)")}
          <TextInput value={host} onChange={setHost} placeholder="169.254.199.99" spellCheck={false} />
        </label>
      ) : null}

      <div className="carplay-actions">
        {tool.actions.map((a) => (
          <Button
            key={a.action}
            variant={a.write ? "primary" : "ghost"}
            icon={a.write ? "download" : "search"}
            disabled={!present || running}
            onClick={() => void run(a)}
          >
            {loc(a.label)}
          </Button>
        ))}
        {running ? (
          <Button variant="ghost" icon="x" onClick={stop}>
            {tr("Abbrechen")}
          </Button>
        ) : null}
      </div>

      {running || lines.length ? (
        <div className="carplay-log" ref={logRef}>
          {running && !lines.length ? (
            <div className="carplay-log-line">
              <Spinner size={14} /> {tr("Läuft …")}
            </div>
          ) : null}
          {lines.map((l, i) => (
            <div key={i} className={l.err ? "carplay-log-line err" : "carplay-log-line"}>
              {l.line}
            </div>
          ))}
        </div>
      ) : null}
    </div>
  );
}

function ProjectCard({ project }: { project: CarPlayProject }) {
  const installText = project.install
    .map((i) =>
      i === "sd"
        ? tr("SD-Karte im Gerät")
        : i === "usb"
          ? tr("USB-Stick im Gerät")
          : i === "enet"
            ? tr("ENET-Kabel vom PC")
            : i === "obd"
              ? tr("OBD vom PC")
              : tr("Eigenes Programm"),
    )
    .join(" · ");

  return (
    <Card className="carplay-project">
      <div className="carplay-project-head">
        <div className="grow">
          <h3 className="section-title">{project.name}</h3>
          <div className="carplay-repo">{project.repo}</div>
        </div>
        <Licence project={project} />
      </div>

      <div className="carplay-features">
        <Feature on={project.carplay} label={tr("Apple CarPlay")} />
        <Feature on={project.androidAuto} label={tr("Android Auto")} />
        <Feature on={project.cluster} label={tr("Karte im Kombiinstrument")} />
      </div>

      <div className="carplay-units">
        {project.units.map((u) => (
          <span key={u} className="carplay-unit">
            {u}
          </span>
        ))}
      </div>

      <div className="hint carplay-install">
        <Icon name="download" size={14} /> {tr("Einbau: %1", installText)}
      </div>

      {project.needsMfi ? (
        <Note tone="var(--warn)" icon="key" title={tr("Eigene Apple-MFi-Dateien nötig")}>
          {tr(
            "Dieses Gerät braucht eine eigene Apple-MFi-Identität (certificate.p7b und identity.pk8). Weder das Projekt noch Cloud-Diag liefert sie, und ein fremder Schlüssel wird nicht eingebaut.",
          )}
        </Note>
      ) : null}

      <ol className="carplay-steps">
        {project.steps.map((step, i) => (
          <li key={i}>{loc(step)}</li>
        ))}
      </ol>

      {project.note ? <div className="subtle carplay-note">{loc(project.note)}</div> : null}

      {project.tool ? <ToolRunner tool={project.tool} /> : null}

      <div className="carplay-actions">
        <Button variant="primary" icon="download" onClick={() => open(project.release)}>
          {tr("Projektseite öffnen")}
        </Button>
        <Button variant="ghost" icon="globe" onClick={() => open(gh(project.repo))}>
          {tr("Quellcode und Anleitung")}
        </Button>
      </div>
    </Card>
  );
}

export default function CarPlayPage() {
  const [brand, setBrand] = useState<Brand>("bmw");
  const projects = projectsFor(brand);

  return (
    <Page className="carplay-page">
      <PageHeader
        eyebrow={tr("NACHRÜSTEN")}
        title={tr("CarPlay und Android Auto")}
        subtitle={tr(
          "Apple CarPlay oder Android Auto auf älteren Audi- und BMW-Geräten mit quelloffenen Projekten. Cloud-Diag zeigt dir, welches Projekt zu deinem Gerät passt, und führt dich durch den Einbau.",
        )}
      />

      <Note icon="info" title={tr("So läuft es")}>
        {tr(
          "Cloud-Diag schreibt hier nichts ins Auto und spielt nichts von selbst ein. Die Projektdateien kommen von der Seite des jeweiligen Projekts, jedes unter seiner eigenen Lizenz. Mit \"Nur privat\" markierte Projekte dürfen nicht verkauft oder gegen Geld eingebaut werden.",
        )}
      </Note>

      <Segmented
        value={brand}
        onChange={setBrand}
        options={[
          { value: "bmw", label: "BMW" },
          { value: "audi", label: "Audi" },
        ]}
      />

      <div className="carplay-list">
        {projects.map((p) => (
          <ProjectCard key={p.id} project={p} />
        ))}
      </div>
    </Page>
  );
}

// Nachrüsten > CarPlay und Android Auto: a guide to the open projects that add
// Apple CarPlay or Android Auto (and the map in the cluster) to older Audi and
// BMW head units. Cloud-Diag reads nothing from the car here and installs
// nothing by itself: it shows which project fits the chosen unit, its licence
// and the steps, and opens the project's own release page. The project files
// are never carried inside Cloud-Diag, so every project keeps its own licence.
//
// To add a project Alp finds later, extend PROJECTS in carplay/catalog.ts.
import { useState } from "react";
import { Button, Card, Note, Page, PageHeader, Pill, Segmented } from "../components/ui";
import { Icon } from "../components/Icon";
import { call } from "../api";
import { language, translator } from "../i18n";
import { type Brand, type CarPlayProject, gh, type Localized, projectsFor } from "./carplay/catalog";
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

// All control units over CAN (EcuPage.cpp): asks each one through UDS
// whether it is there, what it is and what it has stored. Works with a plain
// ELM327 on most cars from about 2008. Older VW and Audi go through the KKL
// page instead.
import { useEffect, useMemo, useRef, useState } from "react";
import { call } from "../api";
import type { BrandFamily, DtcInfo, UdsEcuRow } from "../api";
import { Icon, type IconName } from "../components/Icon";
import { confirm } from "../components/Modal";
import { FindingRow } from "../components/Tiles";
import { toast } from "../components/Toast";
import { TermStrip } from "../components/Term";
import { Button, Card, Page, PageHeader, Progress, Select, cx, type Option } from "../components/ui";
import { translator } from "../i18n";
import { useAppEvent, useBackendEvent } from "../lib/hooks";
import { isActive, unitName } from "../lib/unitFaults";
import { navigate } from "../shell/nav";
import { findCar } from "../state/garage";
import { addScan, scanNews, scanUnit } from "../state/scans";
import { session, useProMode, useSession } from "../state/session";
import { ExpertCard } from "./ecu/ExpertCard";
import { shortDateTime } from "./garage/shared";
import "./EcuPage.css";

const tr = translator("caruspex::EcuPage");

// EcuKind of data/EcuAddresses.h.
const Kind = {
  Engine: 0, Gearbox: 1, Brakes: 2, Airbag: 3, Steering: 4, Instruments: 5, Gateway: 6,
  Body: 7, Climate: 8, Parking: 9, Lighting: 10, Doors: 11, Seats: 12, Infotainment: 13,
  Battery: 14, Charger: 15, Hybrid: 16, Other: 17,
} as const;

function hexId(id: number, extended: boolean): string {
  return id.toString(16).toUpperCase().padStart(extended ? 8 : 3, "0");
}

function kindIcon(kind: number): IconName {
  switch (kind) {
    case Kind.Engine: return "engine";
    case Kind.Gearbox: return "sliders";
    case Kind.Brakes: return "stop";
    case Kind.Airbag: return "shield";
    case Kind.Steering: return "steering";
    case Kind.Instruments: return "gauge";
    case Kind.Gateway: return "cpu";
    case Kind.Climate: return "thermometer";
    case Kind.Battery:
    case Kind.Charger:
    case Kind.Hybrid: return "battery";
    case Kind.Lighting: return "lightbulb";
    default: return "cpu";
  }
}

// The name from the address list, or, for the generic sweep where the list
// only knows the address, the name the unit reports itself (DID F197).
// severityColour() of FaultsPage.cpp; critical is a brighter red there.
function severityTone(severity: number): string {
  switch (severity) {
    case 0: return "var(--info)";
    case 1: return "var(--good)";
    case 2: return "var(--warn)";
    case 3: return "var(--bad)";
    case 4: return "color-mix(in srgb, var(--bad) 78%, var(--text))";
    default: return "var(--text-muted)";
  }
}

function Fact({ label, value }: { label: string; value: string }) {
  return (
    <>
      <span className="hint ecu-fact-key">{label}</span>
      <span className="mono ecu-fact-value ltr">{value}</span>
    </>
  );
}

/** A unit of the list: request and answer id (the BMW units share 6F1). */
function unitKey(r: UdsEcuRow): string {
  return `${r.request}:${r.response}`;
}

/** The selected unit; a unit asked by its request alone (left out of the
 *  scan) is found by the request. */
function isUnit(r: UdsEcuRow, selected: string | null): boolean {
  return selected === unitKey(r) || selected === String(r.request);
}

export default function EcuPage() {
  const connected = useSession((s) => s.connected);
  const pro = useProMode();
  const brand = useSession((s) => s.identity?.codeBrand ?? "");
  const vin = useSession((s) => s.vin);
  const stnBuses = useSession((s) => s.stnBuses);
  const leftOut = useSession((s) => s.udsLeftOut);

  const [families, setFamilies] = useState<BrandFamily[]>([]);
  const [family, setFamily] = useState("");
  const [brandFamily, setBrandFamily] = useState<string | null>(null);
  const [running, setRunning] = useState(false);
  const [progress, setProgress] = useState<{ value: number; total: number } | null>(null);
  const [status, setStatus] = useState("");
  const [emptyText, setEmptyText] = useState(() => tr("Noch nicht gesucht. Verbinden, dann auf Steuergeräte suchen."));
  // In the order they answered. A unit is its request and its answer id:
  // the BMW units all share the request 6F1.
  const [rows, setRows] = useState<UdsEcuRow[]>([]);
  const [selected, setSelected] = useState<string | null>(null);
  const [infos, setInfos] = useState<Record<string, DtcInfo>>({});
  const asked = useRef(new Set<string>());
  // The units of the scan that runs, for the garage.
  const found = useRef(new Map<string, UdsEcuRow>());

  useEffect(() => {
    void call("ecu_families").then(setFamilies, () => setFamilies([]));
  }, []);

  const options = useMemo<Option<string>[]>(() => {
    const out: Option<string>[] = [{ value: "", label: tr("Alle üblichen Adressen durchsuchen (langsamer)") }];
    for (const f of families) {
      out.push({ value: f.key, label: tr("Adressliste %1", f.label) });
      if (f.key === "BMW") out.push({ value: "BMW*", label: tr("BMW und Mini: alle 128 Adressen (langsamer, findet alles)") });
      // The body buses of Ford and GM, only with an OBDLink or a J2534
      // interface that has the transceiver and only for a car of that brand.
      if (f.key === "FORD" && brandFamily === "FORD" && stnBuses.includes("ms")) {
        out.push({ value: "FORD@MS", label: tr("Ford: Karosseriegeräte am MS-CAN (OBDLink oder J2534)") });
      }
      if (f.key === "GM" && brandFamily === "GM" && stnBuses.includes("sw")) {
        out.push({ value: "GM@SW", label: tr("GM: Karosseriegeräte am Single-Wire-CAN (OBDLink oder J2534)") });
      }
    }
    return out;
  }, [families, brandFamily, stnBuses]);
  const otherBus = family === "FORD@MS" || family === "GM@SW";

  // setBrand(): every recognised car preselects its address list, or the
  // generic sweep when its brand has none.
  useEffect(() => {
    if (!vin) return;
    let stale = false;
    void call("brand_family", { brand }).then(
      (key) => !stale && setBrandFamily(key),
      () => !stale && setBrandFamily(""),
    );
    return () => {
      stale = true;
    };
  }, [vin, brand]);
  useEffect(() => {
    if (brandFamily === null) return;
    setFamily(options.some((o) => o.value === brandFamily) ? brandFamily : "");
  }, [brandFamily, options]);

  // setConnected(false): whatever ran is over.
  useEffect(() => {
    if (connected) return;
    setRunning(false);
    setProgress(null);
  }, [connected]);

  // The fault texts and severities with the brand of the car.
  useEffect(() => {
    for (const r of rows) {
      for (const d of r.dtcs) {
        const key = `${brand}|${d.code}`;
        if (asked.current.has(key)) continue;
        asked.current.add(key);
        void call("lookup_dtc", { code: d.code, brand }).then(
          (info) => setInfos((m) => ({ ...m, [key]: info })),
          () => asked.current.delete(key),
        );
      }
    }
  }, [rows, brand]);

  useBackendEvent("uds_scan_started", ({ total, generic }) => {
    setRunning(true);
    found.current.clear();
    setRows([]);
    setSelected(null);
    setEmptyText(tr("Suche läuft ..."));
    setProgress({ value: 0, total });
    setStatus(generic ? tr("Durchsucht %1 Adressen. Das dauert ein, zwei Minuten.", total) : tr("Fragt %1 bekannte Steuergeräte.", total));
  });

  useBackendEvent("uds_scan_progress", ({ name, index, total }) => {
    setProgress({ value: index, total });
    setStatus(tr("Frage %1 (%2 von %3)", name, index + 1, total));
  });

  useBackendEvent("uds_ecu_result", ({ row }) => {
    found.current.set(unitKey(row), row);
    setRows((list) => {
      const at = list.findIndex((r) => unitKey(r) === unitKey(row));
      if (at < 0) return [...list, row];
      const next = list.slice();
      next[at] = row;
      return next;
    });
    // The first unit that answers is shown; later ones only join the list.
    setSelected((current) => (current === null ? unitKey(row) : current));
  });

  useBackendEvent("uds_scan_finished", ({ present, withFaults, cancelled, note, notAsked, reason }) => {
    setRunning(false);
    setProgress(null);
    if (note) {
      setStatus(note);
      setEmptyText(note);
      return;
    }
    let text = tr("%1 Steuergeräte gefunden, %2 davon mit Fehlern.", present, withFaults);
    if (cancelled) text += ` ${tr("Abgebrochen.")}`;
    if (present === 0) {
      text = tr(
        "Kein Steuergerät hat geantwortet. Manche Autos lassen über die Buchse nur das Motorsteuergerät antworten, dann hilft nur die Werkstatt.",
      );
      setEmptyText(text);
    }
    // The count alone would read as if every unit had been asked.
    if (notAsked) text += ` ${tr("Nicht gefragte Steuergeräte: %1. %2", notAsked, reason ?? "")}`;
    for (const u of session.get().udsLeftOut) text += ` ${tr("Nicht abgefragt: %1 (%2)", u.name, hexId(u.request, false))}.`;
    if (!cancelled) {
      const units = [...found.current.values()].map(scanUnit);
      const news = scanNews(findCar(vin)?.scans ?? [], units);
      if (news) {
        text += ` ${tr("Seit dem Suchlauf vom %1: %2 Fehlercodes neu, %3 weg. Der Vergleich steht in der Garage.", shortDateTime(news.when), news.added, news.gone)}`;
      }
      addScan(vin, units);
    }
    found.current.clear();
    setStatus(text);
    toast(text, withFaults > 0 ? "warning" : "success");
  });

  useBackendEvent("uds_left_out_result", ({ request, name, present }) => {
    // The line under the bar still says that it was not asked.
    setStatus("");
    if (present) setSelected(String(request));
    else toast(tr("%1 hat nicht geantwortet.", name), "info");
  });

  useBackendEvent("uds_clear_result", ({ ok, message }) => {
    toast(message, ok ? "success" : "error");
  });

  // "ecus-run" and "ecus-run:<family>" of MainWindow::showPageByName.
  useAppEvent<string>("dev:page", (name) => {
    if (!name.startsWith("ecus-run")) return;
    navigate("ecus");
    void call("scan_uds", { family: name.slice(9) });
  });

  const current = selected === null ? undefined : rows.find((r) => isUnit(r, selected));

  const clearUnit = async (r: UdsEcuRow) => {
    const ok = await confirm({
      title: tr("Fehler löschen"),
      text: tr(
        "Den Fehlerspeicher von %1 löschen? Ein Fehler, dessen Ursache noch besteht, kommt wieder. Bei Airbag und ABS erst die Ursache beheben.",
        r.name,
      ),
      confirm: tr("Fehler löschen"),
      cancel: tr("Abbrechen"),
      danger: true,
      icon: "trash",
    });
    if (ok) void call("clear_uds_ecu", { request: r.request, response: r.response, extended29: r.extended29, name: r.name });
  };

  return (
    <Page className="ecu-page">
      <PageHeader
        eyebrow={tr("Werkstatt")}
        title={tr("Alle Steuergeräte")}
        subtitle={tr(
          "Fragt über CAN jedes Steuergerät einzeln: Motor, Getriebe, ABS, Airbag, Kombi, Klima und mehr. Mit einem normalen ELM327, bei den meisten Autos ab etwa 2008. Ältere VW und Audi gehen über das KKL-Kabel.",
        )}
      />
      <TermStrip ids={["ecu", "uds", "can", "kwp", "elm327", "kkl"]} />

      <div className="ecu-bar">
        <Select className="ecu-family" value={family} options={options} onChange={setFamily} />
        <Button
          variant="primary"
          icon="search"
          disabled={!connected || running}
          busy={running}
          onClick={() => void call("scan_uds", { family })}
        >
          {tr("Steuergeräte suchen")}
        </Button>
        {running ? (
          <Button variant="ghost" onClick={() => void call("cancel_scan")}>
            {tr("Abbrechen")}
          </Button>
        ) : null}
      </div>
      {otherBus && !running ? (
        <div className="subtle ecu-status">
          {tr(
            "Das Gerät schaltet für die Suche auf den anderen CAN-Bus der Buchse um und danach zurück. Live-Werte pausieren so lange.",
          )}
        </div>
      ) : null}
      {progress ? <Progress value={progress.total > 0 ? (100 * progress.value) / progress.total : 0} /> : null}
      {status ? <div className="subtle ecu-status">{status}</div> : null}

      {leftOut.map((unit) => (
        <Card className="ecu-left-out fade-in" key={unit.request}>
          <Icon name="alert" size={20} className="ecu-left-out-icon" />
          <div className="grow">
            <div className="ecu-left-out-title">{tr("Nicht abgefragt: %1 (%2)", unit.name, hexId(unit.request, false))}</div>
            <div className="hint wrap">
              {tr("Das Abfragen kann bei manchen Autos dieser Marke die Alarmanlage auslösen. Fehler in diesem Gerät fehlen deshalb in der Liste.")}
            </div>
          </div>
          <Button disabled={!connected || running} onClick={() => void call("ask_left_out_unit", { request: unit.request })}>
            {tr("Trotzdem abfragen")}
          </Button>
        </Card>
      ))}

      <div className="ecu-columns">
        <Card className="ecu-list-card">
          {rows.length === 0 ? (
            <div className="ecu-list-empty" />
          ) : (
            <ul className="ecu-list" role="listbox">
              {rows.map((r) => {
                const count = r.dtcs.length;
                // A BMW keeps hundreds of old entries: only codes failing
                // now, confirmed or pending count as faults.
                const active = r.dtcs.filter(isActive).length;
                const tone = active > 0 ? "var(--bad)" : count > 0 ? "var(--warn)" : "var(--good)";
                const summary =
                  active > 0
                    ? tr("%1 aktiv, %2 im Verlauf", active, count - active)
                    : count > 0
                      ? tr("nur Verlauf: %1", count)
                      : tr("in Ordnung");
                return (
                  <li key={unitKey(r)} className="fade-in">
                    <button
                      type="button"
                      role="option"
                      aria-selected={isUnit(r, selected)}
                      className={cx("ecu-item", isUnit(r, selected) && "on")}
                      onClick={() => setSelected(unitKey(r))}
                    >
                      <span className="ecu-item-icon" style={{ color: tone }}>
                        <Icon name={kindIcon(r.kind)} size={18} />
                      </span>
                      <span className="ecu-item-text">
                        <span className="ecu-item-name">{unitName(r)}</span>
                        <span className="ecu-item-sub">
                          <span className="mono ltr">{hexId(r.request, r.extended29)}</span>
                          {"  ·  "}
                          <span style={{ color: tone }}>{summary}</span>
                        </span>
                      </span>
                    </button>
                  </li>
                );
              })}
            </ul>
          )}
        </Card>

        {current ? (
          <div className="ecu-side">
            <Card className="ecu-detail fade-in" key={current.request}>
              <div>
                <h2 className="page-title ecu-name">{unitName(current)}</h2>
                <div className="hint">
                  {tr("Anfrage %1, Antwort %2", hexId(current.request, current.extended29), hexId(current.response, current.extended29))}
                </div>
              </div>
              <div className="ecu-facts">
                {current.systemName ? <Fact label={tr("Bezeichnung")} value={current.systemName} /> : null}
                {current.partNumber ? <Fact label={tr("Teilenummer")} value={current.partNumber} /> : null}
                {current.softwareVersion ? <Fact label={tr("Software")} value={current.softwareVersion} /> : null}
                {current.hardwareVersion ? <Fact label={tr("Hardware")} value={current.hardwareVersion} /> : null}
                {current.serial ? <Fact label={tr("Seriennummer")} value={current.serial} /> : null}
              </div>
              {current.note ? <div className="hint wrap">{current.note}</div> : null}
              <hr className="divider" />
              <h3 className="section-title">{tr("Fehlerspeicher")}</h3>
              <div className="ecu-faults">
                {!current.dtcsRead ? (
                  <FindingRow
                    icon="info"
                    tint="var(--info)"
                    title={tr("Fehlerspeicher nicht lesbar")}
                    text={tr("Das Steuergerät hat geantwortet, gibt seinen Fehlerspeicher aber nicht heraus.")}
                  />
                ) : current.dtcs.length === 0 ? (
                  <FindingRow icon="check-circle" tint="var(--good)" title={tr("Kein Fehler gespeichert")} />
                ) : null}
                {current.dtcs.map((d) => {
                  const info = infos[`${brand}|${d.code}`];
                  const text = info?.known ? info.text : d.text;
                  const state: string[] = [];
                  if (d.testFailed) state.push(tr("gerade aktiv"));
                  if (d.confirmed) state.push(tr("gespeichert"));
                  else if (d.pending) state.push(tr("vorläufig"));
                  if (d.warningLamp) state.push(tr("Warnlampe an"));
                  let detail = state.join(" · ");
                  if (d.failureText) detail = `${d.failureText} · ${detail}`;
                  if (info?.known && info.sourceNote) detail += ` · ${info.sourceNote}`;
                  if (info?.advice) detail += `\n${info.advice}`;
                  return (
                    <FindingRow
                      key={d.code}
                      icon="alert"
                      tint={severityTone(info ? info.severity : 2)}
                      title={
                        <>
                          <span className="mono ltr">{d.code}</span>
                          {"  "}
                          {text}
                        </>
                      }
                      text={<span className="wrap">{detail}</span>}
                      meta={info?.severityLabel}
                    />
                  );
                })}
              </div>
              {current.dtcsRead && current.dtcs.length > 0 ? (
                <div>
                  <Button variant="danger" icon="trash" className="ecu-clear" onClick={() => void clearUnit(current)}>
                    {tr("Fehler dieses Steuergeräts löschen")}
                  </Button>
                </div>
              ) : null}
            </Card>
            {pro ? <ExpertCard unit={current} disabled={!connected || running} /> : null}
          </div>
        ) : (
          <Card className="ecu-empty">
            <div className="ecu-empty-inner fade-in" key={emptyText}>
              <Icon name="cpu" size={46} className="faint" />
              <div className="subtle">{emptyText}</div>
            </div>
          </Card>
        )}
      </div>
    </Page>
  );
}

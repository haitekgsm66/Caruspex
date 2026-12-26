// Connecting, step by step: where the socket is, which adapter, then one
// button (ConnectPage.cpp). The page keeps its own picture of the
// connection from the backend events, like the Qt page did with the
// Worker signals MainWindow connected to it, and writes the log lines
// MainWindow wrote before each attempt.
import { useEffect, useRef } from "react";
import { TermStrip } from "../components/Term";
import { Button, Card, Page, PageHeader, Spinner, cx } from "../components/ui";
import { t, translator } from "../i18n";
import { usePhoneLayout } from "../lib/platform";
import { emitApp } from "../lib/store";
import { ReportButton } from "../shell/ProblemDialog";
import { useProMode } from "../state/session";
import { openSetup } from "../state/setup";
import { AdapterOptions } from "./connect/AdapterOptions";
import { FindAdapters } from "./connect/FindAdapters";
import { NoSocketNote } from "./connect/NoSocketNote";
import { ConnectChecklist, adapterAnswered } from "./connect/parts";
import type { ConnectLatest } from "./connect/shared";
import { StepsCard } from "./connect/StepsCard";
import { useAdapterChoice } from "./connect/useAdapterChoice";
import { useBluetooth } from "./connect/useBluetooth";
import { useConnectHandovers } from "./connect/useConnectHandovers";
import { useConnection } from "./connect/useConnection";
import { useVehicleChoice } from "./connect/useVehicleChoice";
import { VehiclePicker } from "./connect/VehiclePicker";
import "./ConnectPage.css";
import "../components/J1939.css";

const tr = translator("caruspex::ConnectPage");
const tbmw = translator("caruspex::BmwPage");
const tf = translator("caruspex::FindAdapters");

export default function ConnectPage() {
  const pro = useProMode();
  // The latest values for the handlers that run outside a render (app events
  // that connect right after changing the mode or the port).
  const latest = useRef({} as ConnectLatest);
  const adapter = useAdapterChoice(latest);
  const { mode, setMode, port, address, replayPath, replayRealTime, enetHost, canDevices, canIndex, canRate, vciSpec, canFd, truck, truckRate } = adapter;
  const bt = useBluetooth(mode);
  const { ble } = bt;
  const vehicle = useVehicleChoice(adapter.setTruck);
  const { generation, year, noSocket } = vehicle;
  const { connected, connecting, cancelling, lost, stateTone, details, error, help, startConnect, cancelConnect } = useConnection(latest);
  latest.current = { mode, port, address, replayPath, replayRealTime, ble, enetHost, canDevices, canIndex, canRate, vciSpec, canFd, truck, truckRate, generation, year, connected, connecting };

  // The hand-overs from other pages and the command line (connect:demo of
  // ?demo among them): registered when the page mounts.
  useConnectHandovers({
    latest,
    refreshPorts: adapter.refreshPorts,
    setPort: adapter.setPort,
    setMode,
    setAddress: adapter.setAddress,
    setTruck: adapter.setTruck,
    setGeneration: vehicle.setGeneration,
    startConnect,
  });

  const stateText = cancelling ? tr("Wird abgebrochen ...") : connecting ? tr("Verbinde ...") : tr("Verbunden");

  // A phone shows the button in a bar at the bottom of the screen, always in
  // reach of the thumb; the card with everything else is longer than the
  // screen. An answer the bar has no room for comes into view.
  const phone = usePhoneLayout();
  const errorBox = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (phone && error !== null) errorBox.current?.scrollIntoView({ block: "start" });
  }, [phone, error]);

  // No diagnostic socket known for this car: the note above the button says
  // so, and the button stays for whoever chose the wrong car or found one.
  const anyway = !connected && mode !== "demo" && mode !== "replay" ? noSocket : null;

  const action = (
    <>
      {connecting ? (
        <Button icon="x" className="connect-button" disabled={cancelling} onClick={cancelConnect}>
          {tr("Abbrechen")}
        </Button>
      ) : (
        <Button
          variant={connected ? "danger" : anyway ? "default" : "primary"}
          icon={connected ? "unplug" : "plug"}
          className={cx("connect-button", !connected && !anyway && "pulse")}
          onClick={() => startConnect()}
        >
          {connected ? tr("Trennen") : mode === "bmw" ? tbmw("Zur BMW-Seite") : anyway ? tr("Trotzdem verbinden") : tr("Verbinden")}
        </Button>
      )}

      {/* "Not connected" stands in the title bar already. */}
      {connecting || connected ? (
        <div className="connect-state">
          {connecting ? <Spinner size={16} /> : null}
          <span className={cx("connect-state-label", stateTone)}>{stateText}</span>
        </div>
      ) : null}
    </>
  );

  return (
    <Page className="connect-page">
      <PageHeader
        eyebrow={tr("Verbindung")}
        title={tr("Mit dem Auto verbinden")}
        subtitle={tr("Adapter in die OBD-Buchse stecken, Zündung an, verbinden. Den Rest findet Caruspex selbst heraus.")}
        actions={
          <Button icon="sparkles" onClick={() => openSetup()}>
            {t("caruspex::Usability", "Einrichtungs-Assistent")}
          </Button>
        }
      />
      {pro ? <TermStrip ids={["obd", "elm327", "kkl", "can", "vin"]} /> : null}

      <div className="connect-columns">
        <StepsCard socketHint={vehicle.socketHint} noSocket={noSocket} truck={truck} motoSteps={vehicle.motoSteps} pro={pro} kkl={vehicle.kkl}>
          {phone ? null : <FindAdapters adapter={adapter} bt={bt} startConnect={startConnect} disabled={connecting || connected} />}
        </StepsCard>

        <Card className="connect-adapter" title={tr("Adapter")}>
          <AdapterOptions adapter={adapter} bt={bt} startConnect={startConnect} pro={pro} />

          <hr className="divider" />

          <VehiclePicker vehicle={vehicle} mode={mode} setMode={setMode} pro={pro} />

          {phone ? null : (
            <>
              <hr className="divider" />
              {anyway && !connecting ? <NoSocketNote gap={anyway} phone={phone} /> : null}
              {action}
            </>
          )}
          {details ? <div className="hint wrap selectable connect-details">{details}</div> : null}

          {error !== null ? (
            <div className="connect-error fade-in" role="alert" ref={errorBox}>
              <div className="connect-error-head">{lost ? tr("Die Verbindung ist abgerissen") : tr("Das hat nicht geklappt")}</div>
              <div className="wrap selectable">{error}</div>
              {help || lost ? null : (
                <div className="subtle">
                  {tr(
                    "Häufige Gründe: Zündung aus, Adapter nicht ganz eingesteckt, falscher " +
                      "Anschluss gewählt, oder ein anderes Programm hält den Anschluss " +
                      "offen. Bei Bluetooth hilft oft, den Adapter neu zu koppeln.",
                  )}
                </div>
              )}
            </div>
          ) : null}
          {/* The adapter itself did not answer: the way on is to look for all
              of them, not to press the same button again. */}
          {error !== null && !lost && !connecting && !phone && mode !== "replay" && !adapterAnswered(help) ? (
            <Button icon="search" className="connect-all" onClick={() => emitApp("connect:search")}>
              {tf("Alle Adapter suchen")}
            </Button>
          ) : null}
          {error !== null && help ? <ConnectChecklist help={help} /> : null}
          {error !== null ? <ReportButton kind={lost ? "lost" : "connect"} error={error} failed /> : null}
          {phone && anyway && !connecting ? <NoSocketNote gap={anyway} phone={phone} /> : null}
        </Card>
      </div>
      {phone ? <div className="connect-bar">{action}</div> : null}
    </Page>
  );
}

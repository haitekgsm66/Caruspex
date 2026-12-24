// The "how to" card of the connection page.
import type { ReactNode } from "react";
import { PLAIN } from "../../brand";
import { Card } from "../../components/ui";
import { translator } from "../../i18n";
import { isIos } from "../../lib/platform";
import { noSocketTitle } from "./NoSocketNote";
import { Step } from "./parts";
import { defaultSocketHint, type SocketGap } from "./shared";
import type { KklNeed } from "./useVehicleChoice";

const tr = translator("caruspex::ConnectPage");
// Texts of the truck option (SAE J1939).
const tk = translator("caruspex::Truck");
const ti = translator("caruspex::Iphone");

// children: the search below the steps, on a wide window.
export function StepsCard({
  socketHint,
  noSocket,
  truck,
  motoSteps,
  pro,
  kkl,
  children,
}: {
  socketHint: string;
  noSocket: SocketGap | null;
  truck: boolean;
  motoSteps: string[];
  pro: boolean;
  kkl: KklNeed;
  children?: ReactNode;
}) {
  const usual = isIos
    ? ti("Einen ELM327-Adapter mit Bluetooth LE oder WLAN in die Buchse stecken.")
    : pro
      ? tr(
          "ELM327 per USB, Bluetooth oder WLAN. Für Airbag, ABS und " +
            "Grundeinstellungen bei VAG bis etwa 2004 ein KKL-Kabel.",
        )
      : tr("Fest in die Buchse stecken. Gebraucht wird ein ELM327-Adapter mit USB, Bluetooth oder WLAN.");
  // What the chosen car needs is said in every mode, not only to pros.
  const adapterText =
    kkl === "only"
      ? tr("Dieses Auto braucht ein KKL-Kabel. Ein ELM327-Adapter passt hier nicht.")
      : kkl === "also" && (isIos || !pro)
        ? `${usual} ${tr("Bei diesem Auto braucht es für Airbag, ABS und weitere Steuergeräte ein KKL-Kabel.")}`
        : usual;
  // A pro needs no lesson in plugging in: only what depends on the car stays.
  const short = PLAIN && pro;
  return (
    <Card className="connect-steps" title={short ? undefined : tr("So geht's")}>
      {!short || noSocket || socketHint !== defaultSocketHint() ? (
        <Step n={1} icon="map-pin" title={tr("Buchse finden")} text={noSocket ? noSocketTitle(noSocket) : socketHint} />
      ) : null}
      {truck ? (
        <div className="connect-moto">
          <div className="connect-step-head">{tk("Beim Lkw")}</div>
          <ul className="subtle">
            <li>
              {tk(
                "Nordamerikanische Lkw: runde 9-polige Diagnosebuchse (Deutsch) im Fahrerhaus, meist unter dem Armaturenbrett auf der Fahrerseite. Schwarz (Typ 1) heißt 250 kbit/s, grün (Typ 2, ab etwa 2016) 500 kbit/s.",
              )}
            </li>
            <li>{tk("Ein Adapterkabel von 9 Polen auf eine 16-polige OBD-Kupplung verbindet den Adapter.")}</li>
            <li>{tk("Europäische Lkw seit Euro 6 haben meist die 16-polige Buchse wie ein Auto.")}</li>
            <li>
              {tk(
                "Lkw haben meist 24 V. Viele billige ELM327-Adapter sind nur für 12 V gebaut und gehen daran kaputt: nur einen Adapter nehmen, der 24 V ausdrücklich verträgt.",
              )}
            </li>
          </ul>
        </div>
      ) : null}
      {motoSteps.length > 0 ? (
        <div className="connect-moto">
          <div className="connect-step-head">{tr("Beim Motorrad")}</div>
          <ul className="subtle">
            {motoSteps.map((line) => (
              <li key={line}>{line}</li>
            ))}
          </ul>
        </div>
      ) : null}
      {!short || kkl ? <Step n={2} icon="cable" title={tr("Adapter einstecken")} text={adapterText} /> : null}
      {short ? null : (
        <>
          <Step
            n={3}
            icon="key"
            title={tr("Zündung an")}
            text={tr(
              "Zündung einschalten. Der Motor darf aus sein, für Live-Werte " + "darf er laufen, aber nur im Freien.",
            )}
          />
          <Step
            n={4}
            icon="plug"
            title={tr("Verbinden")}
            text={tr("Auf Verbinden drücken. Beim ersten Mal dauert es ein paar Sekunden.")}
          />
        </>
      )}
      {children}
    </Card>
  );
}

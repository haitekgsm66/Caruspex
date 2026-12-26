// The expert mode of the control unit page: a request typed as hex bytes for
// the selected unit. Off after every start of the page. What changes the
// unit is asked for, each time, with the bytes as they go out; the backend
// checks the same again (worker/expert.rs).
import { useEffect, useRef, useState } from "react";
import { call } from "../../api";
import type { UdsEcuRow } from "../../api";
import { confirm } from "../../components/Modal";
import { Button, Card, cx } from "../../components/ui";
import { translator } from "../../i18n";
import { useBackendEvent } from "../../lib/hooks";
import { unitName } from "../../lib/unitFaults";

const tr = translator("caruspex::EcuPage");

interface Line {
  unit: string;
  sent: string;
  service: string;
  answer: string;
  message: string;
  ok: boolean | null;
}

const KEPT_LINES = 50;

export function ExpertCard({ unit, disabled }: { unit: UdsEcuRow; disabled: boolean }) {
  const [on, setOn] = useState(false);
  const [text, setText] = useState("");
  const [error, setError] = useState("");
  const [waiting, setWaiting] = useState(false);
  const [open, setOpen] = useState(false);
  const [lines, setLines] = useState<Line[]>([]);
  const held = useRef(false);

  useBackendEvent("expert_reply", ({ answer, ok, message }) => {
    setWaiting(false);
    setLines((all) => all.map((l, i) => (i === 0 && l.ok === null ? { ...l, answer, ok, message } : l)));
  });
  useBackendEvent("expert_session", ({ active }) => {
    setOpen(active);
    held.current = active;
  });
  // Nobody sees a session that stays open behind another page.
  useEffect(
    () => () => {
      if (held.current) void call("expert_end");
    },
    [],
  );

  const send = async () => {
    const check = await call("expert_check", { hex: text });
    setError(check.error);
    if (check.error) return;
    if (check.changes) {
      const yes = await confirm({
        title: tr("Anfrage senden?"),
        text: `${tr("Diese Anfrage kann das Steuergerät %1 verändern: %2.", unitName(unit), check.service)}\n\n${check.hex}`,
        confirm: tr("Senden"),
        cancel: tr("Abbrechen"),
        danger: true,
        icon: "alert",
      });
      if (!yes) return;
    }
    setWaiting(true);
    const line: Line = { unit: unitName(unit), sent: check.hex, service: check.service, answer: "", message: "", ok: null };
    setLines((all) => [line, ...all].slice(0, KEPT_LINES));
    void call("expert_send", {
      request: unit.request,
      response: unit.response,
      extended29: unit.extended29,
      hex: check.hex,
      confirmed: check.changes,
    }).catch(() => setWaiting(false));
  };

  return (
    <Card className="ecu-expert">
      <div className="ecu-expert-head">
        <h3 className="section-title grow">{tr("Expertenmodus")}</h3>
        <Button small onClick={() => setOn(!on)} aria-expanded={on}>
          {on ? tr("Ausschalten") : tr("Einschalten")}
        </Button>
      </div>
      <div className="hint wrap">
        {tr(
          "Eigene Anfragen an das gewählte Steuergerät, zum Beispiel 27, 2E oder 31. Was etwas verändert, wird jedes Mal erst bestätigt. Flashen und Speicherzugriff bleiben gesperrt.",
        )}
      </div>
      {on ? (
        <>
          <form
            className="ecu-expert-form"
            onSubmit={(e) => {
              e.preventDefault();
              if (!disabled && !waiting) void send();
            }}
          >
            <input
              className="input mono ltr grow"
              value={text}
              placeholder="22 F1 90"
              aria-label={tr("Anfrage in Hex")}
              spellCheck={false}
              autoComplete="off"
              onChange={(e) => {
                setText(e.target.value);
                setError("");
              }}
            />
            <Button type="submit" variant="primary" disabled={disabled || waiting || !text.trim()} busy={waiting}>
              {tr("Senden")}
            </Button>
          </form>
          {error ? <div className="ecu-expert-error wrap">{error}</div> : null}
          {open ? (
            <div className="ecu-expert-head">
              <div className="hint grow">{tr("Eine Diagnosesitzung ist offen und wird gehalten.")}</div>
              <Button small disabled={waiting} onClick={() => void call("expert_end")}>
                {tr("Sitzung beenden")}
              </Button>
            </div>
          ) : null}
          {lines.length > 0 ? (
            <ul className="ecu-expert-log">
              {lines.map((l, i) => (
                <li key={lines.length - i}>
                  <div className="hint">{`${l.unit}  ·  ${l.service}`}</div>
                  <div className="mono ltr ecu-expert-bytes">{`> ${l.sent}`}</div>
                  {l.answer ? <div className="mono ltr ecu-expert-bytes">{`< ${l.answer}`}</div> : null}
                  <div className={cx("wrap", l.ok === false ? "ecu-expert-error" : "hint")}>
                    {l.ok === null ? tr("Wartet auf die Antwort ...") : l.message}
                  </div>
                </li>
              ))}
            </ul>
          ) : null}
        </>
      ) : null}
    </Card>
  );
}

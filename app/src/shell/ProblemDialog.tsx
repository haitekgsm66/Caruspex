// "Report a problem": one window, one button. The report is ready when it
// opens; the only question is optional. "What is sent" shows the text of the
// backend, and exactly that text is sent, copied, saved or put on GitHub.
import { useEffect, useRef, useState } from "react";
import { call, type ProblemReports } from "../api";
import { Modal } from "../components/Modal";
import { toast } from "../components/Toast";
import { Button, Note, Spinner, TextInput } from "../components/ui";
import { translator } from "../i18n";
import { BRAND } from "../brand";
import { useStore } from "../lib/store";
import { shortDateTime } from "../pages/garage/shared";
import { closeProblem, crashTitle, problemInput, problemStore, reportProblem, type Problem } from "../state/problem";
import { applySettings, settingsStore, useSettings } from "../state/session";
import { ISSUE_PAGE } from "./ShareRecording";

const tr = translator("caruspex::Problem");
const tc = translator("caruspex::Crash");
const ts = translator("caruspex::Share");

const PRIVATE_PAGE = `${BRAND.repository}/security/advisories/new`;

// GitHub takes about 8000 characters in the address of a new issue. The
// start says what it is about, the end has the last exchanges.
const START = 2000;
const END = 3000;

// The title comes from the cleaned report too: the error on screen may name a
// port or an address.
export function problemIssueUrl(text: string): string {
  const { kind, error = "" } = JSON.parse(text) as { kind?: string; error?: string };
  const report = text.length > START + END ? `${text.slice(0, START)}\n...\n${text.slice(-END)}` : text;
  const first = error.split("\n")[0]!.slice(0, 80);
  const title = `${kind === "crash" ? "Crash" : "Problem"}: ${first}`.replace(/: $/, "");
  const body = ["What I was doing:", "", "", "Report (without vehicle data):", "", "```json", report, "```"].join("\n");
  return `${ISSUE_PAGE}?title=${encodeURIComponent(title)}&body=${encodeURIComponent(body)}`;
}

// The small button at an error message.
export function ReportButton({ error, kind = "error", failed }: { error: string; kind?: string; failed?: boolean }) {
  return (
    <Button small variant="ghost" icon="message" className="report-button" onClick={() => reportProblem({ kind, error, failed })}>
      {tr("Problem melden")}
    </Button>
  );
}

export function ProblemHost() {
  const open = useStore(problemStore, (s) => s.open);
  return open ? <ProblemDialog problem={open} /> : null;
}

type Sent = { state: "sent" | "waiting" | "refused"; number: string };

function ProblemDialog({ problem }: { problem: Problem }) {
  const receiver = useStore(problemStore, (s) => s.receiver);
  const [words, setWords] = useState("");
  const [answer, setAnswer] = useState(false);
  const [contact, setContact] = useState("");
  // The report for what is typed now; null while it is made anew, so nothing
  // can be sent that is not on screen.
  const [text, setText] = useState<string | null>(null);
  const [shown, setShown] = useState("");
  const [sending, setSending] = useState(false);
  const [sent, setSent] = useState<Sent | null>(null);

  const mail = answer ? contact.trim() : "";
  const first = useRef(true);
  useEffect(() => {
    let current = true;
    setText(null);
    const make = () =>
      void call("problem_draft", { input: problemInput(problem, words, mail) })
        .then((report) => {
          if (!current) return;
          setText(report);
          setShown(report);
        })
        .catch((e: unknown) => toast(String(e), "warning"));
    const timer = setTimeout(make, first.current ? 0 : 250);
    first.current = false;
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [problem, words, mail]);

  const ready = text !== null && !sending;
  const send = async () => {
    if (text === null) return;
    setSending(true);
    try {
      setSent(await call("problem_send", { text, automatic: false }));
    } catch {
      setSent({ state: "refused", number: "" });
    }
    setSending(false);
  };
  const copy = async () => {
    if (text === null) return;
    try {
      await navigator.clipboard.writeText(text);
      toast(tr("Kopiert."), "success");
    } catch (e) {
      toast(String(e), "warning");
    }
  };
  const save = async () => {
    if (text === null) return;
    const where = await call("save_text_file", {
      title: tr("Problem melden"),
      suggestedName: "caruspex-report.json",
      filters: [{ name: "JSON (*.json)", extensions: ["json"] }],
      content: text,
    });
    if (where) toast(ts("Gespeichert: %1", where), "success");
  };
  const github = () => {
    if (text !== null) void call("open_url", { url: problemIssueUrl(text) });
  };

  if (sent && sent.state !== "refused") return <Thanks sent={sent} />;

  return (
    <Modal
      icon={problem.crash ? "alert" : "message"}
      title={problem.crash ? crashTitle(problem.live ?? false) : tr("Problem melden")}
      onClose={closeProblem}
      footer={
        <div className="problem-foot">
          <Button variant="ghost" disabled={!ready} onClick={() => void copy()}>
            {tr("Text kopieren")}
          </Button>
          <Button variant="ghost" icon="download" disabled={!ready} onClick={() => void save()}>
            {ts("Datei speichern")}
          </Button>
          <Button variant={receiver ? "ghost" : "primary"} disabled={!ready} onClick={github}>
            {tc("Auf GitHub melden")}
          </Button>
          {receiver ? (
            <Button variant="primary" disabled={!ready} onClick={() => void send()}>
              {sending ? <Spinner size={14} /> : null}
              {mail ? tr("Senden") : tr("Anonym senden")}
            </Button>
          ) : null}
        </div>
      }
    >
      <div className="problem-body">
        {problem.live ? <p>{tc("Die Verbindung zum Auto ist ab jetzt gestört. Bitte Caruspex neu starten.")}</p> : null}
        {problem.error && !problem.crash ? <Note tone="var(--bad)" icon="alert" title={problem.error} /> : null}
        {sent ? (
          <Note tone="var(--warn)" icon="alert">
            {tr("Die Meldung wurde nicht angenommen. Du kannst sie kopieren oder auf GitHub melden.")}
          </Note>
        ) : null}
        <label className="problem-field">
          <span>{tr("Was wolltest du tun? (freiwillig)")}</span>
          <textarea className="textarea problem-words" rows={3} maxLength={1000} value={words} onChange={(e) => setWords(e.target.value)} />
        </label>
        <p className="muted small">
          {tr(
            "Im Bericht steht nichts über dich: kein Name, kein Kennzeichen, keine Fahrgestellnummer. Drin sind der Fehler, die Art von Adapter und Auto und die letzten Anfragen ans Auto.",
          )}
        </p>
        {receiver ? (
          <p className="muted small">{tr("Beim Senden sieht der Server deine IP-Adresse, wie jede Website. In die Meldung kommt sie nicht.")}</p>
        ) : (
          <p className="muted small">{tr("Auf GitHub ist die Meldung öffentlich und braucht ein Konto.")}</p>
        )}
        <details className="problem-more">
          <summary>{tr("Was wird gesendet?")}</summary>
          <pre className="share-sample mono selectable ltr" aria-busy={text === null}>
            {shown}
          </pre>
        </details>
        {receiver ? (
          <details className="problem-more" onToggle={(e) => setAnswer(e.currentTarget.open)}>
            <summary>{tr("Ich möchte eine Antwort")}</summary>
            <label className="problem-field">
              <span>{tr("Deine Mailadresse (freiwillig)")}</span>
              <TextInput value={contact} onChange={setContact} />
            </label>
            <p className="muted small">{tr("Die Adresse steht dann im Bericht. Er ist damit nicht mehr anonym.")}</p>
          </details>
        ) : null}
        <button type="button" className="problem-link" onClick={() => void call("open_url", { url: PRIVATE_PAGE })}>
          {tr("Sicherheitslücke gefunden? Bitte hier privat melden.")}
        </button>
      </div>
    </Modal>
  );
}

function Thanks({ sent }: { sent: Sent }) {
  const { autoReport, autoReportAsked } = useSettings();
  // Offered once, after the first report.
  const [offer] = useState(!autoReport && !autoReportAsked);
  const answer = (autoReport: boolean) => {
    void applySettings({ ...settingsStore.get().values, autoReport, autoReportAsked: true });
    closeProblem();
  };
  return (
    <Modal
      small
      icon="check-circle"
      title={tr("Danke für deine Meldung!")}
      onClose={() => (offer ? answer(false) : closeProblem())}
      footer={
        offer ? (
          <>
            <Button onClick={() => answer(false)}>{tr("Nein")}</Button>
            <Button variant="primary" onClick={() => answer(true)}>
              {tr("Einschalten")}
            </Button>
          </>
        ) : (
          <Button variant="primary" onClick={closeProblem}>
            {ts("Schließen")}
          </Button>
        )
      }
    >
      <div className="problem-body">
        {sent.state === "sent" ? (
          <p>
            {tr("Nummer deiner Meldung:")} <strong className="mono selectable ltr">{sent.number}</strong>
          </p>
        ) : (
          <p>{tr("Gerade kein Internet. Caruspex sendet die Meldung, sobald es wieder geht.")}</p>
        )}
        {offer ? (
          <>
            <h3 className="section-title">{tr("Probleme künftig von selbst anonym melden")}</h3>
            <p className="muted">
              {tr("Klappt etwas nicht, geht der Bericht ohne Nachfrage raus. In den Einstellungen lässt sich das jederzeit abschalten.")}
            </p>
          </>
        ) : null}
      </div>
    </Modal>
  );
}

// "My reports" in the settings: what waits and the numbers of what was sent.
export function MyReports() {
  const open = useStore(problemStore, (s) => s.open);
  const [reports, setReports] = useState<ProblemReports | null>(null);
  const load = () => void call("problem_reports").then(setReports).catch(() => undefined);
  // Again after the window was closed.
  useEffect(load, [open]);
  if (!reports || reports.waiting.length + reports.sent.length === 0) return null;
  const forget = (id: string) => void call("problem_forget", { id }).then(load);
  const when = (seconds: number) => shortDateTime(new Date(seconds * 1000).toISOString());
  return (
    <div className="problem-list">
      <h3 className="section-title">{tr("Meine Meldungen")}</h3>
      <ul>
        {reports.waiting.map((r) => (
          <li key={r.id}>
            <span className="muted">{when(r.when)}</span>
            <span className="grow">{tr("Wartet auf Internet")}</span>
            <Button small variant="ghost" icon="trash" title={tr("Löschen")} onClick={() => forget(r.id)} />
          </li>
        ))}
        {reports.sent.map((r) => (
          <li key={`${r.number}${r.when}`}>
            <span className="muted">{when(r.when)}</span>
            <strong className="mono selectable ltr">{r.number}</strong>
            <span className="grow problem-title">{r.title}</span>
          </li>
        ))}
      </ul>
      <div className="row">
        <span className="hint grow">{tr("Diese Liste liegt nur auf diesem Gerät.")}</span>
        {reports.sent.length > 0 ? (
          <Button small variant="ghost" onClick={() => forget("")}>
            {tr("Liste leeren")}
          </Button>
        ) : null}
      </div>
    </div>
  );
}

// The assistant: a conversation that says what to do next, takes the readings
// itself and explains the result in plain words. The rules are in
// src/assistant; everything stays on this device, until somebody
// writes to the AI.
import { useEffect, useRef, useState } from "react";
import { call } from "../api";
import { askAssistant, askForService, askForTeaching, showExample, writeToAssistant } from "../assistant/start";
import { isFilterCode } from "../assistant/dpf";
import { choose, endTalk, talkStore, type Measuring, type Message } from "../assistant/talk";
import { Icon } from "../components/Icon";
import { toast } from "../components/Toast";
import { Button, Card, Page, PageHeader, Progress, Spinner, TextInput, cx } from "../components/ui";
import { translator } from "../i18n";
import { usePageActive } from "../lib/hooks";
import { useStore } from "../lib/store";
import { navigate } from "../shell/nav";
import { useAllFaults } from "../state/allFaults";
import { useSession } from "../state/session";
import "./AssistantPage.css";

const tr = translator("caruspex::Assistant");
const tw = translator("caruspex::WhatToDoPage");

// More buttons than this are a list, not a question.
const MOST_CODES = 5;

async function copy(lines: readonly string[]): Promise<void> {
  try {
    await navigator.clipboard.writeText(lines.join("\n"));
    toast(tw("In die Zwischenablage kopiert."), "success");
  } catch {
    toast(tw("Kopieren hat nicht geklappt."), "error");
  }
}

function Bubble({ message }: { message: Message }) {
  const { lines, page, link } = message;
  return (
    <div className={cx("talk-bubble fade-in", message.from, message.tone)}>
      <div className="selectable">{message.text}</div>
      {lines && lines.length > 0 ? (
        <ul className={cx("talk-lines selectable", message.note && "talk-note")}>
          {lines.map((line, i) => (
            <li key={i}>{line}</li>
          ))}
        </ul>
      ) : null}
      {message.note && lines ? (
        <Button small icon="file" onClick={() => void copy(lines)}>
          {tw("Kopieren")}
        </Button>
      ) : null}
      {page ? (
        <Button small icon="chevron-right" onClick={() => navigate(page.id)}>
          {page.label}
        </Button>
      ) : null}
      {link ? (
        <Button small variant="ghost" icon="file" title={new URL(link.url).hostname} onClick={() => void call("open_url", { url: link.url })}>
          {link.label}
        </Button>
      ) : null}
    </div>
  );
}

function Measurement({ measuring }: { measuring: Measuring }) {
  return (
    <div className={cx("talk-bubble assistant talk-measure", measuring.holds && "holds")}>
      <div className="strong">{measuring.title}</div>
      <div role="status">{measuring.status}</div>
      <Progress value={measuring.progress * 100} indeterminate={!measuring.holds} />
      <div className="talk-shown num">{measuring.shown}</div>
    </div>
  );
}

function Start() {
  const connected = useSession((s) => s.connected);
  const truck = useSession((s) => s.j1939);
  const haveFaults = useSession((s) => s.haveFaults);
  const faults = useAllFaults();
  const codes = truck ? [] : [...new Set(faults.map((f) => f.code))].sort((a, b) => Number(isFilterCode(b)) - Number(isFilterCode(a)));
  return (
    <>
      <Bubble
        message={{
          from: "assistant",
          text: !connected
            ? tr("Hallo! Verbinde dich mit dem Auto, dann sehe ich mir die Fehler an. Wobei soll ich helfen?")
            : codes.length > 0
              ? tr("Hallo! Diese Fehler habe ich im Auto gefunden. Welchen sollen wir uns ansehen?")
              : haveFaults && !truck
                ? tr("Hallo! Im Auto ist gerade kein Fehler gespeichert. Wobei soll ich helfen?")
                : tr("Hallo! Wobei soll ich helfen?"),
        }}
      />
      <div className="talk-choices">
        {connected ? null : (
          <Button variant="primary" icon="plug" onClick={() => navigate("connect")}>
            {tr("Verbinden")}
          </Button>
        )}
        {codes.slice(0, MOST_CODES).map((code) => (
          <Button key={code} variant={isFilterCode(code) ? "primary" : "default"} icon="alert" onClick={() => askAssistant(code)}>
            <span className="ltr">{code}</span>
          </Button>
        ))}
        <Button icon="wrench" onClick={askForService}>
          {tr("Serviceanzeige zurückstellen")}
        </Button>
        <Button icon="key" onClick={askForTeaching}>
          {tr("Teil oder Schlüssel anlernen")}
        </Button>
        <Button icon="play" onClick={showExample}>
          {tr("Beispiel ansehen: Partikelfilter")}
        </Button>
      </div>
    </>
  );
}

// Where one writes to the AI.
function Write() {
  const free = useStore(talkStore, (s) => !s.running || s.hears);
  const [text, setText] = useState("");
  const send = async () => {
    const message = text.trim();
    if (!free || message === "") return;
    setText("");
    // Not sent after all: what was typed comes back.
    if (!(await writeToAssistant(message))) setText(message);
  };
  return (
    <form
      className="talk-write"
      onSubmit={(e) => {
        e.preventDefault();
        void send();
      }}
    >
      <TextInput
        dir="auto"
        maxLength={2000}
        aria-label={tr("Nachricht an den Assistenten")}
        placeholder={free ? tr("Schreib, was dein Auto macht ...") : tr("Gleich kannst du wieder schreiben ...")}
        value={text}
        onChange={setText}
      />
      <Button type="submit" variant="primary" disabled={!free || text.trim() === ""}>
        {tr("Senden")}
      </Button>
    </form>
  );
}

export default function AssistantPage() {
  const { messages, choices, measuring, running, example, busy } = useStore(talkStore, (s) => s);
  const active = usePageActive();
  const end = useRef<HTMLDivElement>(null);
  const measures = measuring !== null;

  // The newest line in view, like in any chat.
  useEffect(() => {
    if (active && messages.length > 0) end.current?.scrollIntoView({ block: "end" });
  }, [active, messages, choices, measures, busy]);

  return (
    <Page className="talk-page">
      <PageHeader
        eyebrow={tw("DIAGNOSE")}
        title={tr("Assistent")}
        subtitle={tr("Sagt dir Schritt für Schritt, was zu tun ist, und liest die Werte selbst.")}
        actions={
          messages.length > 0 ? (
            <Button icon="refresh" onClick={endTalk}>
              {running ? tr("Beenden") : tr("Neues Gespräch")}
            </Button>
          ) : undefined
        }
      />
      <Card className="talk-card">
        {example ? (
          <div className="talk-example" role="note">
            <Icon name="info" size={16} />
            {tr("Beispiel mit erfundenen Werten, nicht dein Auto.")}
          </div>
        ) : null}
        <div className="talk-list" role="log">
          {messages.length === 0 ? <Start /> : messages.map((m, i) => <Bubble key={i} message={m} />)}
          {measuring ? <Measurement measuring={measuring} /> : null}
          {busy && !measuring ? (
            <div className="talk-busy" role="status">
              <Spinner /> {busy}
            </div>
          ) : null}
          {choices.length > 0 ? (
            <div className="talk-choices">
              {choices.map((c) => (
                <Button key={c.id} variant={c.primary ? "primary" : "default"} onClick={() => choose(c)}>
                  {c.label}
                </Button>
              ))}
            </div>
          ) : null}
          <div ref={end} />
        </div>
        <Write />
      </Card>
    </Page>
  );
}

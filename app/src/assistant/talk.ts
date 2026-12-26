// The conversation of the assistant: what was said, which answers can be
// tapped and what is being measured. It lives outside the page, so it goes on
// when somebody looks at another page in between. One conversation at a time;
// a new one ends the old.
import type { LiveRow } from "../api";
import { createStore } from "../lib/store";
import type { PageId } from "../shell/pages";
import { Sampler, type StepSpec } from "./sampler";

export interface Choice {
  id: string;
  label: string;
  primary?: boolean;
}

export interface Message {
  from: "assistant" | "user";
  text: string;
  // Lines below the text: readings, the note for the workshop.
  lines?: readonly string[];
  // The lines can be copied, for the workshop.
  note?: boolean;
  tone?: "good" | "warn" | "bad";
  page?: { id: PageId; label: string };
  link?: { url: string; label: string };
}

export interface Measuring {
  title: string;
  // What it waits for, or that it measures.
  status: string;
  progress: number;
  // The engine is in the wanted state.
  holds: boolean;
  shown: string;
}

export interface TalkState {
  messages: readonly Message[];
  choices: readonly Choice[];
  measuring: Measuring | null;
  running: boolean;
  // What it is busy with while nothing is measured; empty when it is not.
  busy: string;
  // Somebody listens to what is typed.
  hears: boolean;
  // Made up values: said on the page all the time.
  example: boolean;
}

const EMPTY: TalkState = { messages: [], choices: [], measuring: null, running: false, busy: "", hears: false, example: false };

export const talkStore = createStore<TalkState>(EMPTY);

// Where readings come from: the car, or the example.
export interface Source {
  // Calls back with every batch of readings; `ended` when no more will come.
  listen(rows: (rows: readonly LiveRow[]) => void, ended: () => void): () => void;
}

// Thrown inside a conversation that was ended from outside.
export class Ended extends Error {}

export interface MeasureStep extends StepSpec {
  title: string;
  waiting: (latest: (key: number) => number | undefined) => string;
  working: string;
  show: (latest: (key: number) => number | undefined) => string;
  // Tapped instead of measuring.
  skip: Choice;
  // Ends the measurement early.
  stop?: (latest: (key: number) => number | undefined) => boolean;
}

export interface Watch {
  seconds: number;
  // How long it may take until the readings count, in seconds.
  wait: number;
  title: string;
  waiting: string;
  working: string;
  skip: Choice;
  // Takes the readings; says whether they count.
  rows: (rows: readonly LiveRow[]) => boolean;
  shown: () => string;
}

export type Measured = { kind: "value"; value: number } | { kind: "skipped" } | { kind: "stopped" } | { kind: "lost" };

export class Talk {
  private over = false;
  private readonly onEnd = new Set<() => void>();
  private answer: ((id: string) => void) | null = null;
  private typed: ((text: string) => void) | null = null;

  constructor(readonly source: Source | null) {}

  say(text: string, more: Omit<Message, "from" | "text"> = {}): void {
    this.check();
    this.add({ from: "assistant", text, ...more });
  }

  async ask(choices: readonly Choice[]): Promise<string> {
    this.check();
    talkStore.set({ choices, busy: "" });
    return new Promise<string>((resolve, reject) => {
      const end = () => reject(new Ended());
      this.onEnd.add(end);
      this.answer = (id) => {
        this.onEnd.delete(end);
        resolve(id);
      };
    });
  }

  busy(what: string): void {
    this.check();
    talkStore.set({ busy: what });
  }

  // Waits for something typed or for one of the answers; gives its text.
  async hear(answers: readonly string[] = []): Promise<string> {
    this.check();
    talkStore.set({ choices: answers.map((label) => ({ id: label, label })), hears: true, busy: "" });
    return new Promise<string>((resolve, reject) => {
      const done = (text: string) => {
        this.onEnd.delete(end);
        this.answer = null;
        this.typed = null;
        talkStore.set({ choices: [], hears: false });
        resolve(text);
      };
      const end = () => reject(new Ended());
      this.onEnd.add(end);
      this.answer = done;
      this.typed = done;
    });
  }

  // The user typed something; false when nobody listens.
  type(text: string): boolean {
    const typed = this.typed;
    if (this.over || !typed) return false;
    this.add({ from: "user", text });
    typed(text);
    return true;
  }

  async measure(step: MeasureStep): Promise<Measured> {
    this.check();
    const source = this.source;
    if (!source) return { kind: "lost" };
    const sampler = new Sampler(step);
    const latest = (key: number) => sampler.reading(key);
    talkStore.set({ choices: [step.skip], busy: "" });
    return new Promise<Measured>((resolve, reject) => {
      let stopListening: () => void = () => undefined;
      const finish = (result: Measured | null) => {
        clearInterval(timer);
        stopListening();
        this.onEnd.delete(end);
        this.answer = null;
        if (result) {
          talkStore.set({ measuring: null, choices: [] });
          resolve(result);
        } else reject(new Ended());
      };
      const end = () => finish(null);
      const look = () => {
        const now = Date.now();
        // A reading that stopped coming no longer counts.
        sampler.feed([], now);
        if (step.stop?.(latest)) return finish({ kind: "stopped" });
        const value = sampler.result(now);
        if (value !== undefined) return finish({ kind: "value", value });
        const holds = sampler.holds(now);
        talkStore.set({
          measuring: { title: step.title, status: holds ? step.working : step.waiting(latest), progress: sampler.progress(now), holds, shown: step.show(latest) },
        });
      };
      const timer = setInterval(look, 250);
      this.onEnd.add(end);
      this.answer = () => finish({ kind: "skipped" });
      look();
      stopListening = source.listen(
        (rows) => sampler.feed(rows, Date.now()),
        () => finish({ kind: "lost" }),
      );
    });
  }

  // Listens to the car while `rows` says that it counts, for some seconds.
  async watch(w: Watch): Promise<"done" | "skipped" | "timeout" | "lost"> {
    this.check();
    const source = this.source;
    if (!source) return "lost";
    talkStore.set({ choices: [w.skip], busy: "" });
    return new Promise((resolve, reject) => {
      let stopListening: () => void = () => undefined;
      const begun = Date.now();
      let counted = 0;
      let holds = false;
      let before = begun;
      const finish = (result: "done" | "skipped" | "timeout" | "lost" | null) => {
        clearInterval(timer);
        stopListening();
        this.onEnd.delete(end);
        this.answer = null;
        if (result) {
          talkStore.set({ measuring: null, choices: [] });
          resolve(result);
        } else reject(new Ended());
      };
      const end = () => finish(null);
      const look = () => {
        const now = Date.now();
        if (holds) counted += now - before;
        before = now;
        if (counted >= w.seconds * 1000) return finish("done");
        if (now - begun >= (w.wait + w.seconds) * 1000) return finish("timeout");
        talkStore.set({ measuring: { title: w.title, status: holds ? w.working : w.waiting, progress: counted / (w.seconds * 1000), holds, shown: w.shown() } });
      };
      const timer = setInterval(look, 250);
      this.onEnd.add(end);
      this.answer = () => finish("skipped");
      look();
      stopListening = source.listen(
        (rows) => {
          holds = w.rows(rows);
        },
        () => finish("lost"),
      );
    });
  }

  lastFromUser(): string {
    return talkStore.get().messages.filter((m) => m.from === "user").at(-1)?.text ?? "";
  }

  // The user tapped an answer.
  choose(choice: Choice): void {
    const answer = this.answer;
    if (this.over || !answer) return;
    this.answer = null;
    this.add({ from: "user", text: choice.label });
    talkStore.set({ choices: [] });
    answer(choice.id);
  }

  end(): void {
    if (this.over) return;
    this.over = true;
    for (const fn of [...this.onEnd]) fn();
  }

  private check(): void {
    if (this.over) throw new Ended();
  }

  private add(message: Message): void {
    talkStore.set((s) => ({ messages: [...s.messages, message] }));
  }
}

let current: Talk | null = null;

export function choose(choice: Choice): void {
  current?.choose(choice);
}

export function type(text: string): boolean {
  return current?.type(text) ?? false;
}

export function endTalk(): void {
  current?.end();
  current = null;
  talkStore.set(EMPTY);
}

// Starts a conversation and tidies up after it, however it ends. `before`: it
// goes on under these messages.
export async function startTalk(run: (talk: Talk) => Promise<void>, source: Source | null = null, example = false, tidy?: () => void, before: readonly Message[] = []): Promise<void> {
  endTalk();
  const talk = new Talk(source);
  current = talk;
  talkStore.set({ running: true, example, messages: before });
  try {
    await run(talk);
  } catch (e) {
    if (!(e instanceof Ended)) throw e;
  } finally {
    tidy?.();
    if (current === talk) talkStore.set({ running: false, measuring: null, choices: [], busy: "", hears: false });
  }
}

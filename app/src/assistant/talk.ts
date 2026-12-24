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
  // Made up values: said on the page all the time.
  example: boolean;
}

const EMPTY: TalkState = { messages: [], choices: [], measuring: null, running: false, example: false };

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

export type Measured = { kind: "value"; value: number } | { kind: "skipped" } | { kind: "stopped" } | { kind: "lost" };

export class Talk {
  private over = false;
  private readonly onEnd = new Set<() => void>();
  private answer: ((id: string) => void) | null = null;

  constructor(readonly source: Source | null) {}

  say(text: string, more: Omit<Message, "from" | "text"> = {}): void {
    this.check();
    this.add({ from: "assistant", text, ...more });
  }

  async ask(choices: readonly Choice[]): Promise<string> {
    this.check();
    talkStore.set({ choices });
    return new Promise<string>((resolve, reject) => {
      const end = () => reject(new Ended());
      this.onEnd.add(end);
      this.answer = (id) => {
        this.onEnd.delete(end);
        resolve(id);
      };
    });
  }

  async measure(step: MeasureStep): Promise<Measured> {
    this.check();
    const source = this.source;
    if (!source) return { kind: "lost" };
    const sampler = new Sampler(step);
    const latest = (key: number) => sampler.reading(key);
    talkStore.set({ choices: [step.skip] });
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

export function endTalk(): void {
  current?.end();
  current = null;
  talkStore.set(EMPTY);
}

// Starts a conversation and tidies up after it, however it ends.
export async function startTalk(run: (talk: Talk) => Promise<void>, source: Source | null = null, example = false, tidy?: () => void): Promise<void> {
  endTalk();
  const talk = new Talk(source);
  current = talk;
  talkStore.set({ running: true, example });
  try {
    await run(talk);
  } catch (e) {
    if (!(e instanceof Ended)) throw e;
  } finally {
    tidy?.();
    if (current === talk) talkStore.set({ running: false, measuring: null, choices: [] });
  }
}

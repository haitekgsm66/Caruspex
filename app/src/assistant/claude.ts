// The free chat of the assistant with Claude. The program sends only the
// conversation to the server of the publisher; key, model, instructions, tools
// and limits are there (server/asistan). The history only ever grows: Claude's
// earlier thinking is valid only in exactly the conversation it came from.
import { call } from "../api";
import { language, translator } from "../i18n";
import { runTool } from "./aiTools";
import { whatsApp, withoutVin } from "./contact";
import type { Message, Talk } from "./talk";

const tr = translator("caruspex::Assistant");

// The instructions and tools of the server this program goes with.
export const VERSION = 1;
// Requests for one message of the user. More means it runs in a circle.
const MOST_ROUNDS = 12;
const RETRY_MS = 4000;

type Block =
  | { type: "text"; text: string }
  | { type: "tool_use"; id: string; name: string; input: unknown }
  | { type: "tool_result"; tool_use_id: string; content: string; is_error: boolean }
  // Goes back as it came.
  | { type: "thinking" | "redacted_thinking" };
interface Param {
  role: "user" | "assistant";
  content: string | Block[];
}
interface Reply {
  content: Block[];
  stop_reason: string;
}

// Why the server gave no answer: its own word, or "offline".
class Refused extends Error {}

// Hexadecimal and random: says nothing about the computer or its owner.
const randomId = () => crypto.randomUUID().replaceAll("-", "");

const DEVICE_KEY = "caruspex.assistant.device";
let device = "";

// Lets the server count the conversations of one installation.
function deviceId(): string {
  if (device) return device;
  try {
    device = localStorage.getItem(DEVICE_KEY) ?? "";
    if (!device) localStorage.setItem(DEVICE_KEY, (device = randomId()));
  } catch {
    device ||= randomId();
  }
  return device;
}

function firstMessage(before: readonly Message[], text: string): string {
  if (before.length === 0) return text;
  const lines = before.map((m) => `${m.from === "user" ? "User" : "Program"}: ${[m.text, ...(m.lines ?? [])].join("\n")}`);
  return `<earlier_on_this_page>\n${lines.join("\n")}\n</earlier_on_this_page>\n\n${text}`;
}

function read(body: string): (Partial<Reply> & { error?: { type?: string } }) | null {
  try {
    return JSON.parse(body) as ReturnType<typeof read>;
  } catch {
    // The error page of a web server, for example.
    return null;
  }
}

async function askOnce(messages: Param[], chat: string): Promise<Reply> {
  const body = JSON.stringify({ version: VERSION, language: language(), device: deviceId(), chat, messages });
  const answer = await call("ai_request", { body }).catch(() => {
    throw new Refused("offline");
  });
  const parsed = read(answer.body);
  if (answer.status === 200 && Array.isArray(parsed?.content) && parsed.stop_reason) return parsed as Reply;
  throw new Refused(parsed?.error?.type ?? "off");
}

async function ask(messages: Param[], chat: string): Promise<Reply> {
  try {
    return await askOnce(messages, chat);
  } catch (e) {
    if (!(e instanceof Refused) || e.message !== "busy") throw e;
    await new Promise((resolve) => setTimeout(resolve, RETRY_MS));
    return askOnce(messages, chat);
  }
}

function whatFailed(why: string): string {
  switch (why) {
    case "offline":
      return tr("Ich komme gerade nicht ins Internet. Hängt der Computer am WLAN des Adapters, hat er oft keine andere Verbindung.");
    case "busy":
      return tr("Die KI ist gerade überlastet. Versuch es in einer Minute noch einmal.");
    case "limit_device":
      return tr("Deine freien Gespräche mit der KI sind für diesen Monat aufgebraucht. Schreib uns einfach direkt.");
    case "limit_chat":
      return tr("Dieses Gespräch ist zu lang geworden. Fang ein neues an oder schreib uns direkt.");
    case "limit_today":
    case "limit_total":
      return tr("Die KI macht gerade Pause, weil sie sehr viel gefragt wurde. Schreib uns einfach direkt.");
    case "old_program":
      return tr("Diese Version des Programms ist zu alt für die KI. Lade bitte die neue von unserer Webseite.");
    default:
      return tr("Die KI ist im Moment nicht erreichbar. Schreib uns einfach direkt.");
  }
}

// Everything until Claude waits for the user again. True: it went well.
async function turn(talk: Talk, history: Param[], chat: string): Promise<boolean> {
  for (let round = 0; round < MOST_ROUNDS; round++) {
    talk.busy(tr("Ich denke nach ..."));
    let reply: Reply;
    try {
      reply = await ask(history, chat);
    } catch (e) {
      const why = e instanceof Refused ? e.message : "off";
      // Without internet WhatsApp would not open either.
      talk.say(whatFailed(why), { tone: "warn", link: why === "offline" ? undefined : whatsApp() });
      return false;
    }
    if (reply.stop_reason !== "end_turn" && reply.stop_reason !== "tool_use") {
      // Refused or cut off: its tool calls may be incomplete and must not run.
      talk.say(reply.stop_reason === "refusal" ? tr("Dabei kann ich nicht helfen. Frag mich gern etwas anderes zu deinem Auto.") : tr("Die Antwort ist abgerissen. Versuch es bitte noch einmal."), { tone: "warn", link: whatsApp() });
      return false;
    }
    const { content } = reply;
    // An empty turn may not go back.
    if (content.length > 0) history.push({ role: "assistant", content });
    const calls: Extract<Block, { type: "tool_use" }>[] = [];
    for (const block of content) {
      if (block.type === "text" && block.text.trim()) talk.say(block.text.trim());
      if (block.type === "tool_use") calls.push(block);
    }
    if (calls.length === 0) return true;
    const results: Block[] = [];
    // One after the other: they share the adapter and the user.
    for (const c of calls) {
      talk.busy(tr("Ich sehe nach ..."));
      const { content: result, failed } = await runTool(talk, c.name, c.input);
      results.push({ type: "tool_result", tool_use_id: c.id, content: withoutVin(result), is_error: failed });
    }
    history.push({ role: "user", content: results });
  }
  talk.say(tr("Ich komme so nicht weiter. Unsere Fachleute sehen sich das gern an."), { tone: "warn", link: whatsApp() });
  return true;
}

export async function aiTalk(talk: Talk, before: readonly Message[]): Promise<void> {
  const chat = randomId();
  const history: Param[] = [];
  let text = firstMessage(before, talk.lastFromUser());
  for (;;) {
    const start = history.length;
    history.push({ role: "user", content: withoutVin(text) });
    const well = await turn(talk, history, chat);
    if (well) {
      text = await talk.hear();
      continue;
    }
    // The failed attempt never happened, so it can simply be asked again.
    history.length = start;
    const again = tr("Noch einmal versuchen");
    const next = await talk.hear([again]);
    if (next !== again) text = start === 0 ? firstMessage(before, next) : next;
  }
}

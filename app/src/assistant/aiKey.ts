// Whether the chat with Claude can be used here. The key itself is kept by
// the backend and never comes back.
import { call } from "../api";
import { createStore } from "../lib/store";

export const aiStore = createStore<{ ready: boolean }>({ ready: false });

export async function askAiReady(): Promise<void> {
  aiStore.set({ ready: (await call("ai_ready").catch(() => false)) === true });
}

// False: what was pasted is no key.
export async function setAiKey(key: string): Promise<boolean> {
  const taken = await call("ai_set_key", { key });
  if (taken) aiStore.set({ ready: key.trim() !== "" });
  return taken;
}

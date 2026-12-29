// SPDX-License-Identifier: AGPL-3.0-only
// What the window knows and does, apart from how it looks. The hub has the chats; this keeps what is shown of them.
import type * as Hub from "./hub";
import type { Chat, ChatId, Connection, Message } from "./hub";

export type Model =
  | { state: "starting" }
  | { state: "ready"; name: string }
  | { state: "none" }
  | { state: "failed"; problem: string };

/** The one reply being written, in whichever chat. */
type Writing = {
  id: ChatId;
  asked: string;
  /** Set once the hub has saved the question. */
  askedId: number | null;
  text: string;
  stopping: boolean;
};

/** Problems come without a capital letter, some of them starting with a file's path. */
export const sentence = (problem: unknown) => {
  const s = problem instanceof Error ? problem.message : String(problem);
  return s.charAt(0).toUpperCase() + s.slice(1);
};

export const isPrivate = (id: ChatId | null) => typeof id === "string";
export const titleOf = (chat: Chat) => (chat.private ? "Private chat" : chat.title || "New chat");
export const isOurs = (chat: Chat) => !chat.source || chat.source === "frazy";

export function appName(source: string): string {
  return { jan: "Jan", lmstudio: "LM Studio" }[source] ?? source;
}

/** The list under its headings, by the day of the last message. */
export function byDay(chats: Chat[], now = new Date()): { name: string; chats: Chat[] }[] {
  const day = (back: number) => new Date(now.getFullYear(), now.getMonth(), now.getDate() - back).getTime();
  const at = (c: Chat) => c.updated_at ?? c.created_at ?? 0;
  const [today, yesterday] = [day(0), day(1)];
  return [
    { name: "Today", chats: chats.filter((c) => at(c) >= today) },
    { name: "Yesterday", chats: chats.filter((c) => at(c) >= yesterday && at(c) < today) },
    { name: "Earlier", chats: chats.filter((c) => at(c) < yesterday) },
  ].filter((g) => g.chats.length);
}

export class Chats {
  connection = $state<Connection>({ state: "connecting" });
  model = $state<Model>({ state: "starting" });
  /** The list is here: until then the window only says that it's starting. */
  loaded = $state(false);
  saved = $state.raw<Chat[]>([]);
  private = $state.raw<Chat[]>([]);
  /** `null`: a new chat, which the hub gets with its first message. */
  openId = $state<ChatId | null>(null);
  messages = $state.raw<Message[]>([]);
  writing = $state<Writing | null>(null);
  /** Something that went wrong, shown above the message box until the next step. */
  problem = $state<string | null>(null);
  /** What is typed but not sent, for each chat. */
  #drafts = $state<Record<string, string>>({});

  #hub: typeof Hub;
  /** Each connection has its own number: an answer that belongs to an earlier one is ignored. */
  #connections = 0;
  #opened = 0;
  #reply: Promise<void> = Promise.resolve();
  #sending = false;

  constructor(hub: typeof Hub) {
    this.#hub = hub;
  }

  get open(): Chat | null {
    return [...this.private, ...this.saved].find((c) => c.id === this.openId) ?? null;
  }

  get draft(): string {
    return this.#drafts[String(this.openId)] ?? "";
  }

  set draft(text: string) {
    this.#drafts[String(this.openId)] = text;
  }

  get writingHere(): boolean {
    return this.writing !== null && this.writing.id === this.openId;
  }

  get canSend(): boolean {
    const ready = this.model.state === "ready" || this.model.state === "starting";
    return this.connection.state === "connected" && ready && !this.writing && this.draft.trim() !== "";
  }

  async onConnection(now: Connection): Promise<void> {
    this.connection = now;
    const mine = ++this.#connections;
    this.model = { state: "starting" };
    if (now.state !== "connected") return;
    await Promise.all([this.#startEngine(mine), this.#reload(mine)]);
  }

  /** After a problem with the engine. */
  startEngine(): Promise<void> {
    return this.#startEngine(this.#connections);
  }

  async #startEngine(mine: number): Promise<void> {
    this.model = { state: "starting" };
    let model: Model;
    try {
      const { model: name } = await this.#hub.startEngine();
      model = name ? { state: "ready", name } : { state: "none" };
    } catch (e) {
      model = { state: "failed", problem: sentence(e) };
    }
    if (mine === this.#connections) this.model = model;
  }

  /** After connecting: the hub may be another one than before. */
  async #reload(mine: number): Promise<void> {
    await this.#reply; // one that was cut off ends first
    if (mine !== this.#connections) return;
    if (!(await this.#list())) return;
    this.loaded = true;
    if (this.openId === null) return;
    if (this.open) {
      await this.show(this.openId);
    } else {
      const wasPrivate = isPrivate(this.openId);
      this.startNew();
      if (wasPrivate) this.problem = "Your private chat is gone, because a part of Frazy had to restart.";
    }
  }

  async #list(): Promise<boolean> {
    try {
      const all = await this.#hub.listChats();
      this.saved = all.saved;
      this.private = all.private;
      return true;
    } catch (e) {
      this.problem = sentence(e);
      return false;
    }
  }

  startNew(): void {
    this.#opened++;
    this.openId = null;
    this.messages = [];
    this.problem = null;
  }

  async startPrivate(): Promise<void> {
    // One that nothing was said in yet will do.
    if (isPrivate(this.openId) && !this.messages.length && !this.writingHere) return;
    try {
      const chat = await this.#hub.createChat(true);
      this.private = [chat, ...this.private];
      await this.show(chat.id);
    } catch (e) {
      this.problem = sentence(e);
    }
  }

  async show(id: ChatId): Promise<void> {
    const mine = ++this.#opened;
    this.problem = null;
    if (id !== this.openId) {
      this.openId = id;
      this.messages = [];
    }
    try {
      const { messages } = await this.#hub.getChat(id);
      if (mine === this.#opened) this.messages = messages;
    } catch (e) {
      if (mine === this.#opened) this.problem = sentence(e);
    }
  }

  /** Send what is typed. */
  send(): Promise<void> {
    if (!this.canSend || this.#sending) return Promise.resolve();
    this.#sending = true;
    this.#reply = this.#send(this.draft.trim()).finally(() => (this.#sending = false));
    return this.#reply;
  }

  async #send(text: string): Promise<void> {
    this.problem = null;
    let id = this.openId;
    if (id === null) {
      const opened = this.#opened;
      try {
        const chat = await this.#hub.createChat(false);
        id = chat.id;
        this.saved = [chat, ...this.saved];
      } catch (e) {
        this.problem = sentence(e);
        return;
      }
      this.#drafts["null"] = "";
      // Unless another chat was opened meanwhile.
      if (opened === this.#opened) this.openId = id;
    }
    this.#drafts[String(id)] = "";
    this.writing = { id, asked: text, askedId: null, text: "", stopping: false };
    const writing = this.writing;
    let problem: string | null = null;
    try {
      await this.#hub.sendMessage(id, text, (e) => {
        switch (e.event) {
          case "start":
            writing.askedId = e.data.user_message_id;
            void this.#list(); // it has a title now, and is the most recent
            break;
          case "token":
            writing.text += e.data.text;
            break;
          case "error":
            problem = sentence(e.data.message);
        }
      });
    } catch (e) {
      problem = sentence(e);
      // Never taken: it's the user's again.
      if (writing.askedId === null && !this.#drafts[String(id)]) this.#drafts[String(id)] = text;
    }
    // What was kept comes from the hub, so that it shows what it has.
    if (this.connection.state === "connected") {
      const opened = this.#opened;
      const [chat] = await Promise.all([this.#hub.getChat(id).catch(() => null), this.#list()]);
      if (chat && this.openId === id && opened === this.#opened) this.messages = chat.messages;
      else if (this.openId === id) await this.show(id);
    }
    this.writing = null;
    if (problem && this.openId === id) this.problem = problem;
  }

  async stop(): Promise<void> {
    if (!this.writing) return;
    this.writing.stopping = true;
    try {
      await this.#hub.stopReply();
    } catch (e) {
      if (this.writing) this.writing.stopping = false;
      this.problem = sentence(e);
    }
  }

  async rename(id: ChatId, title: string): Promise<void> {
    const name = title.trim();
    if (!name || name === this.saved.find((c) => c.id === id)?.title) return;
    this.problem = null;
    try {
      const chat = await this.#hub.renameChat(id, name);
      this.saved = this.saved.map((c) => (c.id === id ? chat : c));
    } catch (e) {
      this.problem = sentence(e);
    }
  }

  /** Delete a saved chat for good, or close a private one. A reply being written in it ends first. */
  async remove(id: ChatId): Promise<void> {
    this.problem = null;
    try {
      if (this.writing?.id === id && !isPrivate(id)) {
        await this.stop();
        await this.#reply;
      }
      await this.#hub.deleteChat(id);
    } catch (e) {
      this.problem = sentence(e);
      return;
    }
    delete this.#drafts[String(id)];
    this.saved = this.saved.filter((c) => c.id !== id);
    this.private = this.private.filter((c) => c.id !== id);
    if (this.openId === id) this.startNew();
  }
}

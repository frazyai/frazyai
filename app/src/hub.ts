// SPDX-License-Identifier: AGPL-3.0-only
// What the page can ask of the app's Rust side (src-tauri/src/connection.rs and chats.rs).
import { Channel, invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type Connection =
  | { state: "connecting" }
  | { state: "connected"; version: string }
  | { state: "failed"; problem: string };

/** `model` is null when none is chosen yet. */
export type Engine = { state: "running" | "stopped" | "changing"; model: string | null };

/** Calls `on` with the connection as it is now, and again whenever it changes. */
export async function followConnection(on: (c: Connection) => void): Promise<UnlistenFn> {
  let changed = false;
  const stop = await listen<Connection>("connection", (e) => {
    changed = true;
    on(e.payload);
  });
  const now = await invoke<Connection>("connection");
  // A change that arrived meanwhile is newer.
  if (!changed) on(now);
  return stop;
}

/** After "failed": try to connect again. */
export const tryAgain = () => invoke<void>("try_again");

/** Starts the engine if a model is chosen, and answers once it is ready. */
export const startEngine = () => invoke<Engine>("start_engine");

/** A saved chat's ID is a number. A private chat's is text: it exists only in the hub's memory. */
export type ChatId = number | string;

/** The fields the page uses; the hub sends more. */
export type Chat = {
  id: ChatId;
  title: string | null;
  /** The app it comes from; private chats have none. */
  source?: string;
  /** Never given to another chat, unlike `id` once the chat is deleted. */
  source_id?: string;
  private?: true;
  created_at: number | null;
  updated_at: number | null;
};

/** A chat that came up while a reply was written. */
export type ChatRef = { id: number; source_id: string };

export type Message = {
  id: number;
  role: string;
  content: string;
  metadata: {
    tools_used?: string[];
    /** `opened`: the chats the model read. `found`: the others that its search showed it. */
    frazy?: { stopped?: boolean; opened?: ChatRef[]; found?: ChatRef[] };
  };
};

export type ReplyEvent =
  | { event: "start"; data: { user_message_id: number } }
  | { event: "token"; data: { text: string } }
  /** The model looks something up in the other chats. Text, or the end, comes after it. */
  | { event: "looking"; data: { tool: string } }
  | { event: "done"; data: { stopped: boolean } }
  | { event: "error"; data: { message: string } };

type Listed = { conversation: Chat }[];

/** Both most recent first. */
export async function listChats(): Promise<{ saved: Chat[]; private: Chat[] }> {
  const all = await invoke<{ saved: Listed; private: Listed }>("chats");
  const chats = (l: Listed) => l.map((c) => c.conversation);
  return { saved: chats(all.saved), private: chats(all.private) };
}

export const getChat = (id: ChatId) => invoke<{ conversation: Chat; messages: Message[] }>("chat", { id });

/** The other chats with replies that used this saved one. */
export const usedIn = async (id: number) =>
  (await invoke<{ chats: { id: number; title: string | null; replies: number }[] }>("used_in", { id })).chats;

export const createChat = (isPrivate: boolean) => invoke<Chat>("create_chat", { private: isPrivate });

export const renameChat = (id: ChatId, title: string) => invoke<Chat>("rename_chat", { id, title });

/** Deletes a saved chat for good, or closes a private one. */
export const deleteChat = (id: ChatId) => invoke<void>("delete_chat", { id });

/** Settles once the reply has ended. It fails if the hub didn't take the message, or was lost. */
export function sendMessage(id: ChatId, content: string, on: (e: ReplyEvent) => void): Promise<void> {
  const onEvent = new Channel<ReplyEvent>(on);
  return invoke<void>("send_message", { id, content, onEvent });
}

export const stopReply = () => invoke<void>("stop_reply");

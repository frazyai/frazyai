// SPDX-License-Identifier: AGPL-3.0-only
// What the window does, with a stand-in for the hub. Vite, which builds the page, also loads it here.
import assert from "node:assert/strict";
import { after, test } from "node:test";
import { fileURLToPath } from "node:url";
import { createServer } from "vite";
import type { Chat, ChatId, Message, ReplyEvent } from "../src/hub.ts";

const vite = await createServer({
  root: fileURLToPath(new URL("..", import.meta.url)),
  server: { middlewareMode: true, hmr: false, ws: false, watch: null },
  appType: "custom",
  logLevel: "error",
});
after(() => vite.close());
const { Chats, byDay, usedNote } = (await vite.ssrLoadModule("/src/chats.svelte.ts")) as typeof import("../src/chats.svelte.ts");

/** Lets a test hold a reply back and send it piece by piece. */
function standIn() {
  const kept = new Map<ChatId, { chat: Chat; messages: Message[] }>();
  let last = 0;
  let clock = 1000;
  let reply: { on: (e: ReplyEvent) => void; end: () => void; fail: (e: string) => void; id: ChatId; text: string } | null = null;
  const calls: string[] = [];
  const say = (id: ChatId, role: string, content: string, stopped = false) => {
    const { chat, messages } = kept.get(id)!;
    messages.push({ id: ++last, role, content, metadata: stopped ? { frazy: { stopped } } : {} });
    chat.updated_at = ++clock;
    chat.title ??= content;
    return last;
  };
  const listed = (secret: boolean) =>
    [...kept.values()]
      .map((k) => ({ ...k.chat }))
      .filter((c) => !!c.private === secret)
      .sort((a, b) => b.updated_at! - a.updated_at!);
  const finish = (stopped: boolean) => {
    const r = reply!;
    reply = null;
    if (r.text && kept.has(r.id)) say(r.id, "assistant", r.text, stopped);
    r.on({ event: "done", data: { stopped } });
    r.end();
  };
  const hub = {
    model: "stand-in" as string | null,
    refuse: null as string | null,
    startEngine: async () => ({ state: "running" as const, model: hub.model }),
    listChats: async () => ({ saved: listed(false), private: listed(true) }),
    getChat: async (id: ChatId) => {
      const k = kept.get(id);
      if (!k) throw "no such chat";
      return { conversation: { ...k.chat }, messages: [...k.messages] };
    },
    createChat: async (secret: boolean) => {
      const id = secret ? `p${++last}` : ++last;
      const chat: Chat = { id, title: null, created_at: ++clock, updated_at: clock };
      if (secret) chat.private = true;
      else chat.source = "frazy";
      kept.set(id, { chat, messages: [] });
      return { ...chat };
    },
    used: [] as { id: number; title: string | null; replies: number }[],
    usedIn: async (_: number) => hub.used,
    renameChat: async (id: ChatId, title: string) => {
      calls.push(`rename ${title}`);
      kept.get(id)!.chat.title = title;
      return { ...kept.get(id)!.chat };
    },
    deleteChat: async (id: ChatId) => {
      if (typeof id === "number" && reply?.id === id) throw "a reply is being written in this chat: stop it first";
      kept.delete(id);
      if (reply?.id === id) finish(true);
    },
    sendMessage: (id: ChatId, content: string, on: (e: ReplyEvent) => void) =>
      new Promise<void>((end, fail) => {
        if (hub.refuse) return fail(hub.refuse);
        reply = { on, end, fail, id, text: "" };
        on({ event: "start", data: { user_message_id: say(id, "user", content) } });
      }),
    stopReply: async () => {
      calls.push("stop");
      if (reply) finish(true);
    },
  };
  return {
    hub,
    calls,
    kept,
    say,
    write(text: string) {
      reply!.text += text;
      reply!.on({ event: "token", data: { text } });
    },
    look: () => reply!.on({ event: "looking", data: { tool: "recall_search" } }),
    finish: () => finish(false),
    /** The hub dies: private chats and all. */
    crash() {
      const r = reply;
      reply = null;
      if (r?.text && typeof r.id === "number") say(r.id, "assistant", r.text, true);
      for (const id of kept.keys()) if (typeof id === "string") kept.delete(id);
      r?.fail("couldn't talk to the hub");
    },
  };
}

const rest = () => new Promise((r) => setTimeout(r, 5));
async function open() {
  const s = standIn();
  const chats = new Chats(s.hub as never);
  await chats.onConnection({ state: "connected", version: "1" });
  assert.ok(chats.loaded);
  return { s, chats };
}
const said = (c: { messages: Message[] }) => c.messages.map((m) => m.content);

test("a new chat reaches the hub with its first message", async () => {
  const { s, chats } = await open();
  chats.startNew();
  assert.equal(s.kept.size, 0);
  chats.draft = "  ";
  assert.ok(!chats.canSend);
  chats.draft = "Which herbs like shade?";
  const sent = chats.send();
  await rest();
  assert.equal(chats.draft, "");
  assert.ok(chats.writingHere);
  assert.equal(chats.open?.title, "Which herbs like shade?");
  s.write("Mint, ");
  s.write("parsley.");
  assert.equal(chats.writing?.text, "Mint, parsley.");
  chats.draft = "And sun?";
  assert.ok(!chats.canSend, "one reply at a time");
  s.finish();
  await sent;
  assert.equal(chats.writing, null);
  assert.deepEqual(said(chats), ["Which herbs like shade?", "Mint, parsley."]);
  assert.equal(chats.draft, "And sun?", "what was typed meanwhile stays");
  assert.ok(chats.canSend);
});

test("sending twice at once sends once", async () => {
  const { s, chats } = await open();
  chats.draft = "Hello";
  void chats.send();
  void chats.send();
  await rest();
  assert.equal(s.kept.size, 1);
  s.finish();
});

test("another chat can be read while a reply is written", async () => {
  const { s, chats } = await open();
  const other = (await s.hub.createChat(false)).id;
  s.say(other, "user", "Soup?");
  chats.draft = "Tell me a story";
  const sent = chats.send();
  await rest();
  const story = chats.openId!;
  await chats.show(other);
  s.write("Once");
  assert.deepEqual(said(chats), ["Soup?"]);
  assert.ok(!chats.writingHere);
  await chats.show(story);
  assert.ok(chats.writingHere);
  await chats.show(other);
  s.finish();
  await sent;
  assert.deepEqual(said(chats), ["Soup?"], "the other chat's reply isn't shown here");
  await chats.show(story);
  assert.deepEqual(said(chats), ["Tell me a story", "Once"]);
});

test("a message the hub didn't take is given back", async () => {
  const { s, chats } = await open();
  s.hub.refuse = "a reply is already being written: stop it first";
  chats.draft = "Hello";
  await chats.send();
  assert.equal(chats.draft, "Hello");
  assert.equal(chats.problem, "A reply is already being written: stop it first");
  assert.equal(chats.writing, null);
});

test("deleting the chat a reply is written in stops the reply first", async () => {
  const { s, chats } = await open();
  chats.draft = "Hello";
  void chats.send();
  await rest();
  s.write("Hi");
  await chats.remove(chats.openId!);
  assert.deepEqual(s.calls, ["stop"]);
  assert.equal(s.kept.size, 0);
  assert.equal(chats.openId, null);
  assert.deepEqual([chats.saved, chats.messages, chats.problem, chats.writing], [[], [], null, null]);
});

test("a private chat goes when it's closed, with its reply", async () => {
  const { s, chats } = await open();
  await chats.startPrivate();
  const id = chats.openId;
  await chats.startPrivate();
  assert.equal(chats.openId, id, "an empty one is used again");
  chats.draft = "Between us";
  const sent = chats.send();
  await rest();
  assert.equal(chats.private.length, 1);
  assert.equal(chats.saved.length, 0);
  await chats.remove(id!);
  await sent;
  assert.equal(chats.openId, null);
  assert.deepEqual([chats.private, chats.problem, chats.writing], [[], null, null]);
});

test("a hub that restarts: a saved chat comes back, a private one doesn't", async () => {
  const { s, chats } = await open();
  chats.draft = "Hello";
  void chats.send();
  await rest();
  s.write("Hi th");
  s.crash();
  await chats.onConnection({ state: "connecting" });
  assert.ok(chats.loaded, "the chats stay on the screen");
  assert.ok(!chats.canSend);
  await chats.onConnection({ state: "connected", version: "1" });
  assert.deepEqual(said(chats), ["Hello", "Hi th"]);
  assert.equal(chats.messages[1]!.metadata.frazy?.stopped, true);

  await chats.startPrivate();
  s.crash();
  await chats.onConnection({ state: "connected", version: "1" });
  assert.equal(chats.openId, null);
  assert.match(chats.problem!, /private chat is gone/);
});

test("renaming", async () => {
  const { s, chats } = await open();
  const id = (await s.hub.createChat(false)).id;
  await chats.show(id);
  await chats.onConnection({ state: "connected", version: "1" });
  await chats.rename(id, " Soup ");
  await chats.rename(id, "Soup");
  await chats.rename(id, "  ");
  assert.deepEqual(s.calls, ["rename Soup"], "nothing new, nothing asked");
  assert.equal(chats.open?.title, "Soup");
});

test("looking shows until there is text again", async () => {
  const { s, chats } = await open();
  chats.draft = "Which fence did I pick?";
  const sent = chats.send();
  await rest();
  assert.equal(chats.writing?.looking, false);
  s.look();
  assert.equal(chats.writing?.looking, true);
  s.write("The willow one.");
  assert.equal(chats.writing?.looking, false);
  s.finish();
  await sent;
});

test("a reply names the chats it used, and links lead there and back", async () => {
  const { s, chats } = await open();
  const made = async (title: string, source = "frazy") => {
    const id = (await s.hub.createChat(false)).id as number;
    Object.assign(s.kept.get(id)!.chat, { title, source, source_id: `s${id}` });
    return { id, source_id: `s${id}` };
  };
  const [read, found, reused, mine, jan] = [
    await made("Garden"),
    await made("Shed", "jan"),
    await made("Another chat"),
    await made("Fence"),
    await made("From Jan", "jan"),
  ];
  const answer = (id: number, metadata: Message["metadata"]) => {
    s.say(id, "assistant", "The willow one.");
    s.kept.get(id)!.messages.at(-1)!.metadata = metadata;
  };
  const tools_used = ["recall_search"];
  answer(mine.id, { tools_used, frazy: { opened: [read, { id: reused.id, source_id: "deleted" }], found: [found] } });
  answer(mine.id, { tools_used });
  answer(mine.id, {});
  answer(jan.id, { tools_used });
  await chats.onConnection({ state: "connected", version: "1" });
  await chats.show(mine.id);
  const used = chats.messages.map((m) => chats.lookedUp(m));
  assert.deepEqual([used[0]!.read.map((c) => c.title), used[0]!.found.map((c) => c.title)], [["Garden"], ["Shed"]]);
  assert.equal(used[0]!.gone, 1, "an ID that another chat has now is no link");
  assert.deepEqual(used[1], { read: [], found: [], gone: 0 });
  assert.equal(used[2], null);

  assert.equal(chats.cameFrom, null);
  await chats.follow(read.id);
  await chats.follow(found.id);
  assert.equal(chats.cameFrom?.title, "Garden");
  await chats.back();
  assert.equal(chats.open?.title, "Garden");
  await chats.back();
  assert.deepEqual([chats.open?.title, chats.cameFrom], ["Fence", null]);

  await chats.follow(read.id);
  await chats.remove(mine.id);
  assert.equal(chats.cameFrom, null, "no way back to a deleted chat");
  await chats.show(jan.id);
  assert.equal(chats.lookedUp(chats.messages[0]!), null, "an imported chat names none");
});

test("before deleting, the replies that used the chat are named", async () => {
  const { s, chats } = await open();
  assert.equal(await chats.beforeRemoving(1), null);
  s.hub.used = [{ id: 2, title: "Fence", replies: 1 }];
  assert.equal(
    await chats.beforeRemoving(1),
    "Frazy looked in it for a reply in “Fence”. What that reply says about it stays.",
  );
  s.hub.usedIn = async () => Promise.reject("lost");
  assert.match((await chats.beforeRemoving(1))!, /couldn’t check/);
  const chat = (title: string | null, replies = 1) => ({ title, replies });
  assert.match(usedNote([chat("Fence", 2)])!, /for replies in “Fence”\. What those replies say/);
  assert.match(usedNote([chat("A"), chat(null)])!, /in “A” and “New chat”\./);
  assert.match(usedNote(["A", "B", "C", "D"].map((t) => chat(t)))!, /in “A”, “B”, “C” and 1 more chat\./);
});

test("without a model nothing can be sent", async () => {
  const s = standIn();
  s.hub.model = null;
  const chats = new Chats(s.hub as never);
  await chats.onConnection({ state: "connected", version: "1" });
  chats.draft = "Hello";
  assert.equal(chats.model.state, "none");
  assert.ok(!chats.canSend);
});

test("the list's headings follow the calendar", () => {
  const now = new Date(2026, 2, 1, 0, 30);
  const at = (...t: [number, number, number, number]) => new Date(...t).getTime();
  const chat = (id: number, updated_at: number | null) => ({ id, title: null, created_at: 5, updated_at });
  const groups = byDay([chat(1, at(2026, 2, 1, 0)), chat(2, at(2026, 1, 28, 23)), chat(3, at(2026, 1, 27, 23)), chat(4, null)], now);
  assert.deepEqual(groups.map((g) => [g.name, g.chats.map((c) => c.id)]), [["Today", [1]], ["Yesterday", [2]], ["Earlier", [3, 4]]]);
});

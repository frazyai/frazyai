// SPDX-License-Identifier: AGPL-3.0-only
// F0c: search a made-up ChatRecall archive through the pinned core. Archive text is only ever set as
// text (never HTML); matched words come back between private-use marks and become <mark> elements here.
const { invoke } = window.__TAURI__.core;
const $ = (id) => document.getElementById(id);
const START = "\uE000", END = "\uE001";
let timer = null, seq = 0;

function marked(el, snippet) {
  for (const part of snippet.split(START)) {
    const [hit, rest] = part.includes(END) ? part.split(END) : [null, part];
    if (hit !== null) {
      const m = document.createElement("mark");
      m.textContent = hit;
      el.appendChild(m);
    }
    el.appendChild(document.createTextNode(rest));
  }
}

function el(tag, cls, text) {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text !== undefined) e.textContent = text;
  return e;
}

async function openChat(id, li) {
  document.querySelectorAll("#hits li.on").forEach((x) => x.classList.remove("on"));
  li.classList.add("on");
  const chat = await invoke("open_chat", { id });
  const pane = $("chat");
  pane.replaceChildren(el("h2", "", chat.conversation.title || "(untitled)"));
  for (const m of chat.messages) pane.appendChild(el("div", `msg ${m.role}`, m.content));
  pane.hidden = false;
}

async function run() {
  const query = $("q").value.trim();
  const mine = ++seq;
  $("chat").hidden = true;
  if (!query) {
    $("hits").replaceChildren();
    $("toolout").hidden = true;
    $("status").textContent = "";
    return;
  }
  try {
    if ($("tool").checked) {
      const t0 = performance.now();
      const { text, found } = await invoke("recall_tool", { query });
      if (mine !== seq) return;
      $("hits").replaceChildren();
      $("panes").hidden = true;
      $("toolout").textContent = text;
      $("toolout").hidden = false;
      const shown = found.kind === "messages" ? found.found.length : 0;
      $("status").textContent = `recall_search tool: ${shown} messages shown to the model, ${(performance.now() - t0).toFixed(1)} ms round trip`;
      return;
    }
    const t0 = performance.now();
    const r = await invoke("search", { query, anyWords: $("any").checked });
    if (mine !== seq) return;
    $("toolout").hidden = true;
    $("panes").hidden = false;
    const list = $("hits");
    list.replaceChildren();
    for (const h of r.hits) {
      const li = el("li");
      li.appendChild(el("div", "t", h.conversation_title || "(untitled)"));
      const s = el("div", "s");
      marked(s, `${h.role === "user" ? "You" : "Assistant"}: ${h.snippet}`);
      li.appendChild(s);
      const whenMs = h.created_at ?? h.chat_time;
      const when = whenMs ? new Date(whenMs).toLocaleDateString() : "";
      li.appendChild(el("div", "m", `chat ${h.conversation_id} · ${when}`));
      li.addEventListener("click", () => openChat(h.conversation_id, li));
      list.appendChild(li);
    }
    $("status").textContent = `${r.hits.length} results · core search ${(r.micros / 1000).toFixed(2)} ms · round trip ${(performance.now() - t0).toFixed(1)} ms`;
  } catch (e) {
    $("status").textContent = `Error: ${e}`;
  }
}

for (const id of ["q", "any", "tool"]) {
  $(id).addEventListener("input", () => {
    clearTimeout(timer);
    timer = setTimeout(run, 120);
  });
}
invoke("info").then((i) => {
  $("status").textContent = `Made-up archive: ${i.conversations} chats, ${i.messages} messages, schema v${i.schema}`;
});

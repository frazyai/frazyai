// SPDX-License-Identifier: AGPL-3.0-only
// F0b, Tauri 2: the page side of the trial chat window (plain JS, no framework, no bundler).
const { invoke, Channel } = window.__TAURI__.core;
const $ = (id) => document.getElementById(id);
const history = [];
let streaming = false;

function bubble(role, text) {
  const div = document.createElement("div");
  div.className = `msg ${role}`;
  div.textContent = text;
  $("messages").appendChild(div);
  $("messages").scrollTop = $("messages").scrollHeight;
  return div;
}

function setStreaming(on) {
  streaming = on;
  $("send").textContent = on ? "Stop" : "Send";
  $("send").classList.toggle("stop", on);
}

async function send() {
  const text = $("input").value.trim();
  if (!text) return;
  $("input").value = "";
  history.push({ role: "user", content: text });
  bubble("user", text);
  const reply = bubble("assistant", "");
  let answer = "";
  setStreaming(true);
  const channel = new Channel();
  channel.onmessage = (ev) => {
    if (ev.kind === "delta") {
      answer += ev.text;
      reply.textContent = answer;
      $("messages").scrollTop = $("messages").scrollHeight;
    } else {
      if (ev.kind === "error") reply.textContent = answer + `\n[error: ${ev.message}]`;
      if (ev.kind === "done") {
        $("status").textContent = ev.cancelled ? "Stopped" : `${ev.tokensPerSecond.toFixed(0)} tokens/s`;
      }
      if (answer) history.push({ role: "assistant", content: answer });
      setStreaming(false);
    }
  };
  await invoke("send", { messages: history, onEvent: channel });
}

$("composer").addEventListener("submit", (e) => {
  e.preventDefault();
  if (streaming) invoke("cancel");
  else send();
});
$("input").addEventListener("keydown", (e) => {
  if (e.key === "Enter" && !e.shiftKey) {
    e.preventDefault();
    $("composer").requestSubmit();
  }
});

requestAnimationFrame(() => invoke("ui_mark", { name: "window" }));
invoke("start_engine")
  .then((s) => {
    $("status").textContent = `Engine ready in ${s.toFixed(2)} s`;
    $("input").disabled = $("send").disabled = false;
    $("input").focus();
    return invoke("autoprompt");
  })
  .then((p) => {
    if (p) {
      $("input").value = p;
      send();
    }
  })
  .catch((e) => ($("status").textContent = `Engine failed: ${e}`));

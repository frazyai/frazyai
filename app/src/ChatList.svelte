<!-- SPDX-License-Identifier: AGPL-3.0-only -->
<script lang="ts">
  import { tick } from "svelte";
  import Icon from "./Icon.svelte";
  import { byDay, isOurs, titleOf, type Chats } from "./chats.svelte";
  import type { Chat, ChatId } from "./hub";

  let { chats, onopen }: { chats: Chats; onopen: () => void } = $props();

  let menu = $state<{ chat: Chat; from: HTMLElement } | null>(null);
  let renaming = $state<ChatId | null>(null);
  let name = $state("");
  let deleting = $state<Chat | null>(null);
  let usedNote = $state<string | null>(null);
  let dialog = $state<HTMLDialogElement>();
  let nav = $state<HTMLElement>();
  // The headings depend on the day, and the window can stay open past midnight.
  let now = $state(new Date());

  const toMessage = () => tick().then(() => document.getElementById("message")?.focus());

  function open(id: ChatId) {
    onopen();
    void chats.show(id);
  }

  function rename(chat: Chat) {
    if (!isOurs(chat) || chat.private) return;
    name = chat.title ?? "";
    renaming = chat.id;
  }

  async function renamed(save: boolean) {
    const id = renaming;
    if (id === null) return;
    renaming = null;
    if (save) await chats.rename(id, name);
  }

  function closeMenu(back = false) {
    if (back) menu?.from.focus();
    menu = null;
  }

  /** Under its button, inside the window. Set by script: the page allows no styles in the markup. */
  function place(el: HTMLElement) {
    const at = menu!.from.getBoundingClientRect();
    el.style.left = `${Math.min(at.left, innerWidth - el.offsetWidth - 8)}px`;
    el.style.top = `${Math.min(at.bottom + 2, innerHeight - el.offsetHeight - 8)}px`;
    el.querySelector("button")?.focus();
  }

  function inMenu(e: KeyboardEvent) {
    if (e.key === "Escape" || e.key === "Tab") {
      e.preventDefault();
      e.stopPropagation();
      closeMenu(true);
    } else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      const all = [...(e.currentTarget as HTMLElement).querySelectorAll("button")];
      const at = all.indexOf(document.activeElement as HTMLButtonElement);
      all[(at + (e.key === "ArrowDown" ? 1 : all.length - 1)) % all.length]?.focus();
    }
  }

  async function ask(chat: Chat) {
    closeMenu();
    const note = await chats.beforeRemoving(chat.id);
    if (dialog?.open) return;
    deleting = chat;
    usedNote = note;
    dialog?.showModal();
  }

  async function remove() {
    const chat = deleting;
    dialog?.close();
    if (!chat) return;
    await chats.remove(chat.id);
    toMessage();
  }
</script>

<svelte:window onfocus={() => (now = new Date())} onresize={() => closeMenu()} />
<svelte:document
  onpointerdown={(e) => {
    if (menu && !(e.target as Element).closest(".menu, .more")) closeMenu();
  }}
/>

{#snippet row(chat: Chat)}
  {#if renaming === chat.id}
    <div class="row on">
      <input
        aria-label="New name"
        maxlength="200"
        bind:value={name}
        {@attach (el) => {
          el.focus();
          el.select();
        }}
        onblur={() => renamed(true)}
        onkeydown={(e) => {
          if (e.isComposing || (e.key !== "Enter" && e.key !== "Escape")) return;
          e.stopPropagation();
          void renamed(e.key === "Enter");
          tick().then(() => nav?.querySelector<HTMLElement>("[aria-current]")?.focus());
        }}
      />
    </div>
  {:else}
    <div class={["row", { on: chat.id === chats.openId }]}>
      <button
        class="open"
        title={titleOf(chat)}
        aria-current={chat.id === chats.openId ? "true" : undefined}
        onclick={() => open(chat.id)}
        ondblclick={() => rename(chat)}>{titleOf(chat)}</button
      >
      {#if chats.writing?.id === chat.id && chat.id !== chats.openId}
        <span class="busy" role="img" aria-label="A reply is being written"></span>
      {/if}
      {#if !chat.private}
        <button
          class="more"
          aria-label="More for {titleOf(chat)}"
          aria-haspopup="menu"
          aria-expanded={menu?.chat.id === chat.id}
          onclick={(e) => {
            const from = e.currentTarget;
            menu = menu?.chat.id === chat.id ? null : { chat, from };
          }}><Icon name="more" /></button
        >
      {/if}
    </div>
  {/if}
{/snippet}

<aside aria-label="Chats">
  <div class="new">
    <button
      onclick={() => {
        chats.startNew();
        onopen();
        toMessage();
      }}><Icon name="plus" />New chat</button
    >
    <button
      disabled={chats.connection.state !== "connected"}
      onclick={async () => {
        onopen();
        await chats.startPrivate();
        toMessage();
      }}><Icon name="lock" />Private chat</button
    >
  </div>

  <nav bind:this={nav} onscroll={() => closeMenu()}>
    {#if chats.private.length}
      <h2>Open now, not saved</h2>
      {#each chats.private as chat (chat.id)}{@render row(chat)}{/each}
    {/if}
    {#each byDay(chats.saved, now) as day (day.name)}
      <h2>{day.name}</h2>
      {#each day.chats as chat (chat.id)}{@render row(chat)}{/each}
    {/each}
  </nav>

  <div class="model" aria-live="polite">
    {#if chats.connection.state !== "connected"}
      <b>Reconnecting…</b>
      <span>A part of Frazy is restarting</span>
    {:else if chats.model.state === "starting"}
      <b>Getting ready…</b>
      <span>Loading the model</span>
    {:else if chats.model.state === "ready"}
      <b>{chats.model.name}</b>
      <span>Runs on this computer</span>
    {:else if chats.model.state === "none"}
      <b>No model yet</b>
      <span>Frazy needs one to reply</span>
    {:else}
      <b>The model didn’t start</b>
      <span>{chats.model.problem}</span>
      <button onclick={() => chats.startEngine()}>Try again</button>
    {/if}
  </div>
</aside>

{#snippet actions(chat: Chat)}
  <div class="menu" role="menu" tabindex="-1" {@attach place} onkeydown={inMenu}>
    {#if isOurs(chat)}
      <button
        role="menuitem"
        onclick={() => {
          rename(chat); // before the menu goes, and `chat` with it
          closeMenu();
        }}>Rename</button
      >
    {/if}
    <button role="menuitem" onclick={() => ask(chat)}>Delete…</button>
  </div>
{/snippet}
{#if menu}{@render actions(menu.chat)}{/if}

<!-- The event can come late, when the dialog is open again for another chat. -->
<dialog bind:this={dialog} aria-labelledby="delete-title" onclose={() => !dialog?.open && (deleting = null)}>
  <h2 id="delete-title">Delete “{deleting ? titleOf(deleting) : ""}”?</h2>
  <p>It will be erased from this computer for good. This can’t be undone.</p>
  {#if usedNote}<p>{usedNote}</p>{/if}
  <div>
    <button class="button" onclick={() => dialog?.close()}>Cancel</button>
    <button class="button main" onclick={remove}>Delete</button>
  </div>
</dialog>

<style>
  aside {
    height: 100%;
    display: flex;
    flex-direction: column;
    background: var(--side);
    border-right: 1px solid var(--line);
    user-select: none;
    -webkit-user-select: none;
  }
  .new {
    flex: none;
    display: grid;
    gap: 2px;
    padding: 12px 10px 8px;
  }
  .new button {
    display: flex;
    align-items: center;
    gap: 10px;
    min-height: 40px;
    padding: 0 10px;
    border-radius: 8px;
    font-weight: 600;
    text-align: left;
  }
  .new button:not(:disabled):hover,
  .row:hover,
  .row.on {
    background: var(--pick);
  }
  .new button:disabled {
    color: var(--soft);
  }

  nav {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 0 10px 12px;
  }
  nav h2 {
    padding: 14px 10px 4px;
    font-size: 13px;
    font-weight: 600;
    color: var(--soft);
  }
  .row {
    display: flex;
    align-items: center;
    border-radius: 8px;
  }
  .open {
    flex: 1;
    min-height: 38px;
    padding: 0 10px;
    border-radius: 8px;
    font-size: 15px;
    text-align: left;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .more {
    flex: none;
    width: 34px;
    height: 38px;
    display: grid;
    place-items: center;
    border-radius: 8px;
    opacity: 0;
  }
  .row:hover .more,
  .row.on .more,
  .more:focus-visible,
  .more[aria-expanded="true"] {
    opacity: 1;
  }
  .row :focus-visible {
    outline-offset: -2px;
  }
  input {
    flex: 1;
    height: 32px;
    margin: 3px;
    padding: 0 7px;
    font-size: 15px;
    background: var(--page);
    border: 1.5px solid var(--ink);
    border-radius: 6px;
    outline: 0;
    user-select: text;
    -webkit-user-select: text;
  }
  .busy {
    flex: none;
    width: 8px;
    height: 8px;
    margin-right: 6px;
    border-radius: 50%;
    background: var(--ink);
    animation: breathe 0.7s ease-in-out infinite alternate;
  }
  @keyframes breathe {
    to {
      opacity: 0.2;
    }
  }

  .model {
    flex: none;
    max-height: 40%;
    overflow-y: auto;
    padding: 10px 20px 14px;
    border-top: 1px solid var(--line);
    font-size: 13px;
    line-height: 1.4;
    color: var(--soft);
    overflow-wrap: anywhere;
  }
  .model b {
    display: block;
    color: var(--ink);
    font-weight: 600;
  }
  .model button {
    display: block;
    margin-top: 6px;
    color: var(--ink);
    font-weight: 600;
    text-decoration: underline;
    text-underline-offset: 0.2em;
  }

  .menu {
    position: fixed;
    z-index: 5;
    width: 150px;
    padding: 5px;
    background: var(--page);
    border: 1px solid var(--line);
    border-radius: 10px;
    box-shadow: 0 8px 24px #0003;
  }
  .menu button {
    display: block;
    width: 100%;
    min-height: 36px;
    padding: 0 12px;
    border-radius: 6px;
    font-size: 15px;
    text-align: left;
  }
  .menu button:hover,
  .menu button:focus-visible {
    background: var(--ink);
    color: var(--page);
    outline: 0;
  }

  dialog {
    width: min(400px, calc(100% - 40px));
    padding: 24px;
    border: 1px solid var(--line);
    border-radius: 14px;
    background: var(--page);
    color: var(--ink);
  }
  dialog::backdrop {
    background: #0007;
  }
  dialog h2 {
    font-size: 20px;
    line-height: 1.25;
    overflow-wrap: anywhere;
  }
  dialog p {
    margin-top: 8px;
    color: var(--soft);
  }
  dialog div {
    display: flex;
    justify-content: flex-end;
    gap: 10px;
    margin-top: 22px;
  }
</style>

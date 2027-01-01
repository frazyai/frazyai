<!-- SPDX-License-Identifier: AGPL-3.0-only -->
<script lang="ts">
  import { tick } from "svelte";
  import Icon from "./Icon.svelte";
  import Peak from "./Peak.svelte";
  import Reply from "./Reply.svelte";
  import Sources from "./Sources.svelte";
  import { appName, isOurs, isPrivate, titleOf, type Chats } from "./chats.svelte";

  let { chats, onlist }: { chats: Chats; onlist: () => void } = $props();

  const chat = $derived(chats.open);
  const hidden = $derived(isPrivate(chats.openId));
  const writing = $derived(chats.writingHere ? chats.writing : null);
  /** Shown: what was said, without a model's hidden steps or an imported app's instructions. */
  const messages = $derived(
    chats.messages.filter((m) => (m.role === "user" || m.role === "assistant") && m.content.trim()),
  );
  const empty = $derived(!messages.length && !writing);
  const elsewhere = $derived(
    chats.writing && !writing ? [...chats.private, ...chats.saved].find((c) => c.id === chats.writing!.id) : null,
  );
  const backTo = $derived(chats.cameFrom && `Back to “${titleOf(chats.cameFrom)}”`);
  const noModel = $derived(chats.model.state === "none");

  let talk = $state<HTMLElement>();
  let box = $state<HTMLTextAreaElement>();
  /** Follow the reply down, unless the user has scrolled up to read. */
  let following = true;

  $effect(() => {
    void [chats.openId];
    following = true;
  });

  $effect(() => {
    void [messages, writing?.text, writing?.looking, writing?.asked, chats.problem];
    if (writing?.text === "") following = true;
    if (following && talk) talk.scrollTop = talk.scrollHeight;
  });

  // The box grows with its text.
  $effect(() => {
    void chats.draft;
    if (!box) return;
    box.style.height = "36px";
    box.style.height = `${Math.min(150, box.scrollHeight)}px`;
  });

  function act() {
    if (writing) void chats.stop();
    else void chats.send();
    tick().then(() => box?.focus());
  }
</script>

<main class={{ private: hidden, empty }}>
  <div class="peak"><Peak /></div>

  <header>
    <button class="list" aria-label="Show chats" onclick={onlist}><Icon name="list" /></button>
    {#if hidden}
      <p><b>Private chat.</b> Nothing is saved. It’s gone when you close it.</p>
      <button
        class="close"
        onclick={() => {
          if (chats.openId !== null) void chats.remove(chats.openId);
          box?.focus();
        }}>Close chat</button
      >
    {:else if chat}
      {#if chats.cameFrom}
        <button class="back" aria-label={backTo} title={backTo} onclick={() => chats.back()}><Icon name="back" /></button>
      {/if}
      <h1 title={titleOf(chat)}>{titleOf(chat)}</h1>
    {/if}
  </header>

  {#if empty}
    <div class="hello">
      {#if noModel}
        <h1>Frazy needs a model first.</h1>
        <p>The model is the part that thinks. It runs on this computer. Choosing one here is coming soon.</p>
      {:else if hidden}
        <h1>Just between us.</h1>
        <p>Frazy won’t save this chat, or look in your other ones.</p>
      {:else}
        <h1>Where shall we start?</h1>
        <p>Your chats stay on this computer.</p>
      {/if}
    </div>
  {:else}
    <div
      class="talk"
      bind:this={talk}
      onscroll={() => talk && (following = talk.scrollHeight - talk.scrollTop - talk.clientHeight < 40)}
    >
      <div role="log" aria-busy={writing !== null}>
        {#each messages as message (message.id)}
          {#if message.role === "user"}
            <p class="mine">{message.content}</p>
          {:else}
            <div>
              <Reply text={message.content} />
              {#if message.metadata?.frazy?.stopped}<p class="note">This reply was stopped.</p>{/if}
              <Sources {chats} {message} />
            </div>
          {/if}
        {/each}
        {#if writing}
          {#if !messages.some((m) => m.id === writing.askedId)}<p class="mine">{writing.asked}</p>{/if}
          <div>
            {#if writing.text}<Reply text={writing.text} writing />{/if}
            {#if writing.looking}
              <p class="looking"><span class="wait"></span>Looking through your chats…</p>
            {:else}
              <span class="wait" role="img" aria-label="Frazy is writing"></span>
            {/if}
          </div>
        {/if}
      </div>
    </div>
  {/if}

  <form
    onsubmit={(e) => {
      e.preventDefault();
      act();
    }}
  >
    {#if chats.problem}<p class="problem" role="alert">{chats.problem}</p>{/if}
    {#if chat && !isOurs(chat)}
      <p class="aside">This chat comes from {appName(chat.source!)}. You can read it here, but not add to it.</p>
    {:else}
      {#if chats.writing && !writing}
        <p class="aside">
          Frazy is still writing in {elsewhere ? `“${titleOf(elsewhere)}”` : "another chat"}.
          <button type="button" onclick={() => chats.stop()}>Stop it</button>
        </p>
      {/if}
      <div>
        <!-- svelte-ignore a11y_autofocus (writing is what the window is for) -->
        <textarea
          id="message"
          rows="1"
          autofocus
          aria-label="Your message"
          placeholder={noModel ? "No model yet" : "Ask anything"}
          disabled={noModel}
          bind:this={box}
          bind:value={chats.draft}
          onkeydown={(e) => {
            if (e.key !== "Enter" || e.shiftKey || e.isComposing) return;
            e.preventDefault();
            if (!writing) act();
          }}
        ></textarea>
        {#if writing}
          <button class="go" aria-label="Stop the reply" disabled={writing.stopping}><i></i></button>
        {:else}
          <button class="go" aria-label="Send" disabled={!chats.canSend}><Icon name="send" /></button>
        {/if}
      </div>
    {/if}
  </form>
</main>

<style>
  main {
    position: relative;
    isolation: isolate;
    height: 100%;
    display: flex;
    flex-direction: column;
  }
  .peak {
    position: absolute;
    z-index: -1;
    left: 50%;
    top: 46%;
    width: min(66%, 430px);
    transform: translate(-50%, -50%);
  }
  .empty .peak {
    top: calc((100% - 190px) / 2);
    width: min(66%, 430px, calc((100vh - 270px) * 0.966));
  }

  header {
    flex: none;
    display: flex;
    align-items: center;
    gap: 12px;
    min-height: 52px;
    padding: 8px 20px;
  }
  header h1 {
    flex: 1;
    font-size: 17px;
    font-weight: 700;
    letter-spacing: -0.01em;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  header p {
    flex: 1;
    font-size: 14px;
    line-height: 1.35;
  }
  .private header {
    background: var(--ink);
    color: var(--page);
  }
  .private header :focus-visible {
    outline-color: var(--page);
  }
  .close {
    flex: none;
    min-height: 36px;
    padding: 0 14px;
    border: 1.5px solid currentColor;
    border-radius: 18px;
    font-size: 14px;
    font-weight: 600;
  }
  .list,
  .back {
    display: grid;
    flex: none;
    width: 40px;
    height: 40px;
    margin-left: -8px;
    place-items: center;
    border-radius: 8px;
  }
  .list {
    display: none;
  }
  .back {
    margin-right: -4px;
  }
  .back:hover {
    background: var(--pick);
  }

  .hello {
    flex: 1;
    min-height: 0;
    display: grid;
    align-content: end;
    justify-items: center;
    padding: 24px;
    text-align: center;
    text-wrap: balance;
  }
  .hello h1 {
    font-size: clamp(28px, 4vw, 38px);
    line-height: 1.1;
    letter-spacing: -0.02em;
  }
  .hello p {
    margin-top: 12px;
    max-width: 30em;
    color: var(--soft);
  }

  .talk {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 12px 24px 24px;
  }
  .talk > div {
    max-width: 680px;
    margin: 0 auto;
    display: flex;
    flex-direction: column;
    gap: 22px;
  }
  .mine {
    align-self: flex-end;
    max-width: 80%;
    padding: 10px 16px;
    border-radius: 18px;
    background: var(--ink);
    color: var(--page);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .mine::selection {
    background: var(--soft);
  }
  .note {
    margin-top: 6px;
    font-size: 14px;
    color: var(--soft);
  }
  .wait {
    display: inline-block;
    width: 9px;
    height: 9px;
    margin-top: 8px;
    border-radius: 50%;
    background: var(--ink);
    animation: breathe 0.7s ease-in-out infinite alternate;
  }
  .looking {
    display: flex;
    align-items: center;
    gap: 10px;
    color: var(--soft);
  }
  .looking:not(:first-child) {
    margin-top: 12px;
  }
  .looking .wait {
    flex: none;
    margin: 0;
  }
  @keyframes breathe {
    to {
      opacity: 0.2;
    }
  }

  form {
    flex: none;
    padding: 0 24px 20px;
  }
  form > * {
    max-width: 680px;
    margin: 0 auto;
  }
  form > div {
    display: flex;
    align-items: flex-end;
    gap: 8px;
    padding: 6px 6px 6px 18px;
    border: 1.5px solid var(--edge);
    border-radius: 25px;
    background: var(--page);
  }
  form > div:focus-within {
    border-color: var(--ink);
  }
  .private form > div {
    border-style: dashed;
    border-color: var(--ink);
  }
  .problem,
  .aside {
    padding: 8px 4px 12px;
    font-size: 14px;
    text-align: center;
    background: var(--page);
    overflow-wrap: anywhere;
  }
  .problem {
    font-weight: 600;
  }
  .aside {
    color: var(--soft);
  }
  .aside button {
    color: var(--ink);
    font-weight: 600;
    text-decoration: underline;
    text-underline-offset: 0.2em;
  }
  textarea {
    flex: 1;
    height: 36px;
    max-height: 150px;
    padding: 6px 0;
    border: 0;
    outline: 0;
    resize: none;
    background: none;
    line-height: 24px;
  }
  textarea::placeholder {
    color: var(--soft);
    opacity: 1;
  }
  .go {
    flex: none;
    width: 36px;
    height: 36px;
    display: grid;
    place-items: center;
    border-radius: 50%;
    background: var(--ink);
    color: var(--page);
  }
  .go:disabled {
    background: var(--pick);
    color: var(--soft);
  }
  .go i {
    width: 12px;
    height: 12px;
    border-radius: 2px;
    background: currentColor;
  }

  @media (max-width: 640px) {
    .list {
      display: grid;
    }
    header,
    .talk,
    form {
      padding-inline: 16px;
    }
  }
</style>

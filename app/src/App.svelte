<!-- SPDX-License-Identifier: AGPL-3.0-only -->
<script lang="ts">
  import { onMount } from "svelte";
  import ChatList from "./ChatList.svelte";
  import Conversation from "./Conversation.svelte";
  import Peak from "./Peak.svelte";
  import { Chats, sentence } from "./chats.svelte";
  import * as hub from "./hub";

  const chats = new Chats(hub);
  /** In a narrow window the list is hidden until it's asked for. */
  let listOpen = $state(false);

  onMount(() => {
    const following = hub.followConnection((now) => void chats.onConnection(now));
    following.catch((e) => (chats.connection = { state: "failed", problem: String(e) }));
    return () => void following.then((stop) => stop());
  });
</script>

<svelte:window onkeydown={(e) => e.key === "Escape" && (listOpen = false)} />

{#if chats.connection.state === "failed" || !chats.loaded}
  <main class="start" aria-live="polite">
    <div class="peak"><Peak /></div>
    {#if chats.connection.state === "failed"}
      <h1>Frazy didn’t start</h1>
      <p>{sentence(chats.connection.problem)}</p>
      <button class="button main" onclick={() => hub.tryAgain()}>Try again</button>
    {:else if chats.problem}
      <h1>Your chats didn’t open</h1>
      <p>{chats.problem}</p>
    {:else}
      <p>Starting…</p>
    {/if}
  </main>
{:else}
  <div class={["app", { listOpen }]}>
    <div class="list"><ChatList {chats} onopen={() => (listOpen = false)} /></div>
    <!-- Escape does the same, and so does opening a chat. -->
    <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
    <div class="shade" onclick={() => (listOpen = false)}></div>
    <Conversation {chats} onlist={() => (listOpen = true)} />
  </div>
{/if}

<style>
  .start {
    height: 100%;
    display: grid;
    align-content: center;
    justify-items: center;
    gap: 14px;
    padding: 32px;
    overflow-y: auto;
    text-align: center;
    color: var(--soft);
  }
  .start p {
    max-width: 32em;
    overflow-wrap: anywhere;
  }
  h1 {
    font-size: 28px;
    line-height: 1.15;
    letter-spacing: -0.02em;
    color: var(--ink);
  }
  .peak {
    width: 150px;
    margin-bottom: 14px;
  }
  .start .button {
    margin-top: 10px;
  }

  .app {
    position: relative;
    height: 100%;
    display: grid;
    grid-template-columns: 256px minmax(0, 1fr);
    grid-template-rows: minmax(0, 1fr);
  }
  .list {
    min-height: 0;
  }
  .shade {
    display: none;
  }

  @media (max-width: 640px) {
    .app {
      grid-template-columns: minmax(0, 1fr);
    }
    .list {
      position: absolute;
      z-index: 3;
      inset: 0 auto 0 0;
      width: min(280px, 85%);
      visibility: hidden;
      transform: translateX(-100%);
      transition: 0.18s;
    }
    .listOpen .list {
      visibility: visible;
      transform: none;
    }
    .listOpen .shade {
      display: block;
      position: absolute;
      z-index: 2;
      inset: 0;
      background: #0006;
    }
  }
</style>

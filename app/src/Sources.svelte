<!-- SPDX-License-Identifier: AGPL-3.0-only -->
<!-- Under a reply: the chats the model read for it, then the ones that only came up in its search. -->
<script lang="ts">
  import { appName, isOurs, titleOf, type Chats } from "./chats.svelte";
  import type { Chat, Message } from "./hub";

  let { chats, message }: { chats: Chats; message: Message } = $props();
  const used = $derived(chats.lookedUp(message));
  let all = $state(false);
</script>

{#snippet links(list: Chat[])}
  {#each list as chat, i (chat.id)}{i ? (i === list.length - 1 ? " and " : ", ") : ""}<button
      onclick={() => chats.follow(chat.id)}>{titleOf(chat)}</button
    >{isOurs(chat) ? "" : ` (${appName(chat.source!)})`}{/each}
{/snippet}

{#if used}
  <div>
    {#if used.read.length}Looked in {@render links(used.read)}{:else}Looked through your chats{/if}
    {#if used.gone}· {used.gone === 1 ? "1 chat" : `${used.gone} chats`} deleted since{/if}
    {#if used.found.length}
      · <button class="also" aria-expanded={all} onclick={() => (all = !all)}
        >{used.found.length}{used.read.length ? " more" : ""} came up</button
      >
      {#if all}<p>{used.read.length ? "Also came up" : "Came up"}: {@render links(used.found)}</p>{/if}
    {/if}
  </div>
{/if}

<style>
  div {
    margin-top: 10px;
    font-size: 14px;
    line-height: 1.5;
    color: var(--soft);
    overflow-wrap: anywhere;
  }
  button {
    display: inline;
    color: var(--ink);
    font-weight: 600;
    text-align: left;
    text-decoration: underline;
    text-decoration-color: var(--line);
    text-decoration-thickness: 1.5px;
    text-underline-offset: 0.22em;
  }
  button:hover {
    text-decoration-color: currentColor;
  }
  .also {
    color: inherit;
    font-weight: 400;
  }
</style>

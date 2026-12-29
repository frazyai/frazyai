<!-- SPDX-License-Identifier: AGPL-3.0-only -->
<!-- A reply, with the formatting the model gave it. -->
<script lang="ts">
  import { parse, soFar, type Block, type Inline } from "./markdown";
  let { text, writing = false }: { text: string; writing?: boolean } = $props();
  const blocks = $derived(parse(writing ? soFar(text) : text));
</script>

{#snippet line(parts: Inline[])}
  {#each parts as part, i (i)}{#if "inside" in part}{#if part.kind === "bold"}<strong
          >{@render line(part.inside)}</strong
        >{:else}<em>{@render line(part.inside)}</em>{/if}{:else if part.kind === "code"}<code
        >{part.text}</code
      >{:else}{part.text}{/if}{/each}
{/snippet}

{#snippet page(blocks: Block[])}
  {#each blocks as block, i (i)}
    {#if block.kind === "text"}
      <p>{@render line(block.inside)}</p>
    {:else if block.kind === "heading"}
      <p class={["heading", block.level < 3 && "large"]} role="heading" aria-level={Math.min(6, block.level + 2)}>
        {@render line(block.inside)}
      </p>
    {:else if block.kind === "code"}
      <!-- svelte-ignore a11y_no_noninteractive_tabindex (so that the arrow keys can move it sideways) -->
      <pre tabindex="0">{block.text}</pre>
    {:else if block.kind === "list"}
      <svelte:element this={block.first === null ? "ul" : "ol"} start={block.first ?? undefined}>
        {#each block.items as item, n (n)}<li>{@render page(item)}</li>{/each}
      </svelte:element>
    {:else if block.kind === "quote"}
      <blockquote>{@render page(block.blocks)}</blockquote>
    {:else}
      <hr />
    {/if}
  {/each}
{/snippet}

<div>{@render page(blocks)}</div>

<style>
  div {
    overflow-wrap: anywhere;
  }
  p,
  ul,
  ol,
  pre,
  blockquote,
  hr {
    margin: 0;
  }
  div :global(> * + *),
  li :global(> * + *),
  blockquote :global(> * + *) {
    margin-top: 12px;
  }
  p {
    white-space: pre-line;
  }
  .heading {
    font-weight: 700;
  }
  .large {
    font-size: 18px;
  }
  div > :global(* + .heading) {
    margin-top: 20px;
  }
  ul,
  ol {
    padding-left: 26px;
  }
  li + li {
    margin-top: 5px;
  }
  li :global(> ul),
  li :global(> ol) {
    margin-top: 5px;
  }
  code,
  pre {
    font: 14px/1.5 ui-monospace, Menlo, Consolas, "DejaVu Sans Mono", monospace;
    background: var(--field);
  }
  code {
    padding: 1px 5px;
    border-radius: 5px;
    white-space: pre-wrap;
  }
  pre {
    padding: 12px 16px;
    border-radius: 10px;
    overflow-x: auto;
    overflow-wrap: normal;
  }
  blockquote {
    padding-left: 18px;
    color: var(--soft);
  }
  hr {
    border: 0;
    border-top: 1px solid var(--line);
  }
</style>

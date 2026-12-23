<!-- SPDX-License-Identifier: AGPL-3.0-only -->
<script lang="ts">
  import { onMount } from "svelte";
  import { followConnection, startEngine, tryAgain, type Connection } from "./hub";

  type Light = "busy" | "good" | "off" | "bad";
  type Line = { light: Light; text: string; detail?: string };

  let connection = $state<Connection>({ state: "connecting" });
  let engine = $state<Line>({ light: "off", text: "Waiting for the hub" });

  /** Problems come without a capital letter, some of them starting with a file's path. */
  const sentence = (problem: string) => problem.charAt(0).toUpperCase() + problem.slice(1);

  const hub = $derived.by((): Line => {
    switch (connection.state) {
      case "connecting":
        return { light: "busy", text: "Starting…" };
      case "connected":
        return { light: "good", text: "Running", detail: `Version ${connection.version}` };
      case "failed":
        return { light: "bad", text: "Not running", detail: sentence(connection.problem) };
    }
  });

  // Each connection has its own number: an answer that belongs to an earlier one is ignored.
  let current = 0;

  async function onConnection(now: Connection) {
    connection = now;
    const mine = ++current;
    if (now.state !== "connected") {
      engine = { light: "off", text: "Waiting for the hub" };
      return;
    }
    await start(mine);
  }

  async function start(mine: number) {
    engine = { light: "busy", text: "Starting…" };
    let line: Line;
    try {
      const { model } = await startEngine();
      line = model
        ? { light: "good", text: "Ready", detail: model }
        : { light: "off", text: "No model yet", detail: "The engine starts once a model is chosen." };
    } catch (e) {
      line = { light: "bad", text: "Didn’t start", detail: sentence(String(e)) };
    }
    if (mine === current) engine = line;
  }

  onMount(() => {
    const following = followConnection(onConnection);
    following.catch((e) => (connection = { state: "failed", problem: String(e) }));
    return () => void following.then((stop) => stop());
  });
</script>

{#snippet row(name: string, line: Line)}
  <div class="row">
    <dt>{name}</dt>
    <dd>
      <span class="light {line.light}" aria-hidden="true"></span>
      <div>
        {line.text}
        {#if line.detail}<p>{line.detail}</p>{/if}
      </div>
    </dd>
  </div>
{/snippet}

<main>
  <h1>Frazy</h1>
  <dl aria-live="polite">
    {@render row("Hub", hub)}
    {@render row("Engine", engine)}
  </dl>
  {#if connection.state === "failed"}
    <button onclick={() => tryAgain()}>Try again</button>
  {:else if engine.light === "bad"}
    <button onclick={() => start(current)}>Try again</button>
  {/if}
</main>

<style>
  main {
    min-height: 100vh;
    display: grid;
    place-content: center;
    justify-items: center;
    gap: 28px;
    padding: 32px;
  }

  h1 {
    margin: 0;
    font-size: 34px;
    font-weight: 650;
    letter-spacing: -0.02em;
  }

  dl {
    width: min(420px, 100vw - 64px);
    margin: 0;
    border: 1px solid var(--line);
    border-radius: 12px;
    background: var(--raised);
  }

  .row {
    display: grid;
    grid-template-columns: 84px 1fr;
    padding: 14px 18px;
  }

  .row + .row {
    border-top: 1px solid var(--line);
  }

  dt {
    color: var(--quiet);
  }

  dd {
    display: flex;
    gap: 10px;
    margin: 0;
    min-width: 0;
  }

  dd > div {
    min-width: 0;
  }

  p {
    margin: 2px 0 0;
    color: var(--quiet);
    font-size: 13px;
    overflow-wrap: anywhere;
  }

  .light {
    flex: none;
    width: 9px;
    height: 9px;
    margin-top: 6px;
    border-radius: 50%;
    background: var(--off);
  }

  .good {
    background: var(--good);
  }

  .bad {
    background: var(--bad);
  }

  .busy {
    background: var(--busy);
    animation: breathe 1.2s ease-in-out infinite alternate;
  }

  @keyframes breathe {
    to {
      opacity: 0.35;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .busy {
      animation: none;
    }
  }

  button {
    padding: 7px 16px;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--raised);
    color: inherit;
    font: inherit;
  }

  button:hover {
    border-color: var(--quiet);
  }

  button:focus-visible {
    outline: 2px solid var(--busy);
    outline-offset: 2px;
  }
</style>

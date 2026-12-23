// SPDX-License-Identifier: AGPL-3.0-only
// What the page can ask of the app's Rust side (src-tauri/src/connection.rs).
import { invoke } from "@tauri-apps/api/core";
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

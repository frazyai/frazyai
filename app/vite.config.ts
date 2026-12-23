// SPDX-License-Identifier: AGPL-3.0-only
import { svelte } from "@sveltejs/vite-plugin-svelte";
import { defineConfig } from "vite";

export default defineConfig({
  plugins: [svelte()],
  clearScreen: false,
  // The address in tauri.conf.json. Only this computer can reach it.
  server: { host: "127.0.0.1", port: 1420, strictPort: true, watch: { ignored: ["**/src-tauri/**", "**/stage/**"] } },
  // The app's own web view, not every browser: WebView2 and WebKit from macOS 13 on.
  build: { target: ["safari16", "chrome110"], assetsInlineLimit: 0 },
});

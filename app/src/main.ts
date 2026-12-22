// SPDX-License-Identifier: AGPL-3.0-only
import { mount } from "svelte";
import App from "./App.svelte";
import "./app.css";

mount(App, { target: document.getElementById("app")! });

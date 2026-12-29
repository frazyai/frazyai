<!-- SPDX-License-Identifier: AGPL-3.0-only -->
<script lang="ts">
  import { icons } from "./icons";
  let { name }: { name: keyof typeof icons } = $props();
</script>

<svg viewBox="0 0 20 20" class={{ dots: name === "more" }} aria-hidden="true"><path d={icons[name]} /></svg>

<style>
  svg {
    flex: none;
    display: block;
    width: 18px;
    height: 18px;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.7;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .dots {
    stroke-width: 3;
  }
</style>

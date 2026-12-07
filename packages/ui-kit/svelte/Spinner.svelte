<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import { themes } from "../tokens.js";
  import { animateMount } from "./motionAction.js";
  let { id, label = "Loading...", theme = "dark" } = $props();
  let t = $derived(themes[theme] || themes.dark);
</script>
<row {id} role="status" busy={true} gap={6} align="center">
  <panel width={14} height={14} radius={9999} borderColor={t.primary} borderWidth={2} background={t.secondary} use:animateMount={{ trackId: `${id || "spinner"}-pulse`, prop: "opacity", from: 0.35, to: 1.0, duration: 420, easing: "ease-in-out" }} />
  <label fontSize={12} color={t.mutedForeground}>{label}</label>
</row>

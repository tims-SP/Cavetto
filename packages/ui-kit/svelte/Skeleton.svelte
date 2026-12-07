<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import { themes } from "../tokens.js";
  import { animateMount } from "./motionAction.js";
  let { id, width = 120, height = 16, animated = true, repeatCount = 3 } = $props();
</script>
{#if animated}
  <panel {id} {width} {height} radius={4} background={themes.dark.secondary} opacity={0.55} use:animateMount={{ trackId: `${id || "skeleton"}-shimmer`, channel: "opacity", from: 0.35, to: 0.9, duration: 650, easing: "ease_in_out", repeatCount, autoReverse: true }} />
{:else}
  <panel {id} {width} {height} radius={4} background={themes.dark.secondary} opacity={0.6} />
{/if}

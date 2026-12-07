<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import { themes } from "../tokens.js";
  import { animateMount } from "./motionAction.js";
  let { id, width = 120, height = 16, animated = true } = $props();
</script>
{#if animated}
  <panel {id} {width} {height} radius={4} background={themes.dark.secondary} opacity={0.55} use:animateMount={{ trackId: `${id || "skeleton"}-shimmer`, prop: "opacity", from: 0.35, to: 0.9, duration: 650, easing: "ease-in-out" }} />
{:else}
  <panel {id} {width} {height} radius={4} background={themes.dark.secondary} opacity={0.6} />
{/if}

<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import { animateMount } from "./motionAction.js";
  let { id, show = true, enterDuration = 180, exitDuration = 160, exitDurationMs, offsetY = 8, easing = "ease-out", padding, gap, children } = $props();
  let exitMs = $derived(Number(exitDurationMs ?? exitDuration));
</script>
{#if show !== false}
  <panel {id} exitDurationMs={exitMs} exitOffsetY={offsetY} {padding} {gap} use:animateMount={{ trackId: `${id || "transition"}-enter-opacity`, prop: "opacity", from: 0, to: 1, duration: enterDuration, easing }}>
    {@render children?.()}
  </panel>
{/if}

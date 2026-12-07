<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import { animateMount } from "./motionAction.js";
  let { id, prop = "opacity", from = 0, to = 1, value, duration = 220, easing = "spring", spring = null, trackId, action = "start", width, height, padding, background, borderColor, borderWidth, radius, gap, position, top, left, children } = $props();
  let animCfg = $derived({ trackId: trackId || `${id || "animated"}-${prop}`, prop, from, to: Number(value ?? to), duration, easing, action, spring });
</script>
<panel {id} {width} {height} {padding} {background} {borderColor} {borderWidth} {radius} {gap} {position} {top} {left} use:animateMount={animCfg}>
  {@render children?.()}
</panel>

<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import { sharedElementMount } from "./motionAction.js";
  import { motion } from "../tokens.js";
  let { id, sharedId, proxyKind = "live_proxy", spring = motion.spring.smooth, width, height, padding, background, gradient, boxShadow, borderColor, borderWidth, radius, gap, position, top, left, children } = $props();
  let elId = $derived(id || `shared-${sharedId || "item"}`);
</script>
<panel id={elId} {sharedId} {width} {height} {padding} {background} {gradient} {boxShadow} {borderColor} {borderWidth} {radius} {gap} {position} {top} {left} use:sharedElementMount={{ sharedId, elementId: elId, proxyKind, spring }}>
  {@render children?.()}
</panel>

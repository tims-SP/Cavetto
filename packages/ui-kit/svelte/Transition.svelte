<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import { animateMount } from "./motionAction.js";
  import { motion } from "../tokens.js";
  let { id, show = true, enterDuration = motion.duration.compact, easing = "ease_out", spring = null, groupId, padding, gap, children } = $props();
</script>
{#if show !== false}
  <panel {id} motionGroup={groupId} {padding} {gap} use:animateMount={{ trackId: `${id || "transition"}-enter-opacity`, channel: "opacity", from: 0, to: 1, duration: enterDuration, easing, spring, groupId }}>
    {@render children?.()}
  </panel>
{/if}

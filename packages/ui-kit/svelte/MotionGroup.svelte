<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import { motionGroupMount } from "./motionAction.js";
  let { id, groupId, mode = "parallel", staggerMs = 0, trackIds = [], width, height, padding, gap, direction, children } = $props();
  let resolvedGroupId = $derived(groupId || id || "motion-group");
</script>
<panel {id} motionGroup={resolvedGroupId} {width} {height} {padding} {gap} {direction} use:motionGroupMount={{ groupId: resolvedGroupId, mode, staggerMs, trackIds }}>
  {@render children?.()}
</panel>

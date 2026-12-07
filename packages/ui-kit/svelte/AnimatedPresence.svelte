<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import Transition from "./Transition.svelte";
  let { id, present = true, enterDuration = 180, exitDuration = 180, offsetY = 10, padding, gap, children } = $props();
</script>
<Transition {id} show={present !== false} {enterDuration} {exitDuration} {offsetY} {padding} {gap}>
  {@render children?.()}
</Transition>

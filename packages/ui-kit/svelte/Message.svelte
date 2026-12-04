<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import Bubble from "./Bubble.svelte";
  let { id, author = "Agent", text = "", children } = $props();
</script>
<column {id} gap={4} padding={8}><label fontSize={11} fontWeight="bold">{author}</label><Bubble {text}>{@render children?.()}</Bubble></column>

<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import { themes } from "../tokens.js";
  let { id, collapsed = false, width = 220, children } = $props();
</script>
<column {id} width={collapsed ? 56 : width} background={themes.dark.card} padding={8} gap={6}>{@render children?.()}</column>

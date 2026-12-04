<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import { themes } from "../tokens.js";
  let { id, width = 120, height = 16 } = $props();
</script>
<panel {id} {width} {height} radius={4} background={themes.dark.secondary} opacity={0.6} />

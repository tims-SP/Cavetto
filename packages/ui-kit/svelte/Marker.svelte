<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import { themes } from "../tokens.js";
  let { id, color = themes.dark.accent } = $props();
</script>
<panel {id} width={8} height={8} radius={9999} {color} background={color} />

<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import { themes } from "../tokens.js";
  let { id, code = "" } = $props();
</script>
<column {id} padding={10} radius={6} background={themes.dark.background} borderColor={themes.dark.border} borderWidth={1}><label fontSize={12}>{code}</label></column>

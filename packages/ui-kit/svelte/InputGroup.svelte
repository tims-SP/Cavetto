<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import { themes } from "../tokens.js";
  let { id, prefix, suffix, children } = $props();
</script>
<row {id} gap={4} borderColor={themes.dark.border} borderWidth={1} radius={6} padding={4}>
  {#if prefix}<label>{prefix}</label>{/if}
  {@render children?.()}
  {#if suffix}<label>{suffix}</label>{/if}
</row>

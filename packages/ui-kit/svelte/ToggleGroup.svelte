<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import Toggle from "./Toggle.svelte";
  let { id, items = [], value, onValueChange } = $props();
</script>
<row {id} role="group" gap={4}>
  {#each items as it}<Toggle pressed={value === it.value} label={it.label} onPressedChange={() => onValueChange?.(it.value)} />{/each}
</row>

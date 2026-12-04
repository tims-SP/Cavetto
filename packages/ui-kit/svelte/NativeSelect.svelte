<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  let { id, options = [], value, onValueChange } = $props();
</script>
<row {id} role="combobox" gap={4}>
  {#each options as opt}<button selected={value === opt.value} onclick={() => onValueChange?.(opt.value)}>{opt.label}</button>{/each}
</row>

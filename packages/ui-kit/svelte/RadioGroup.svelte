<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  let { id, options = [], value, onValueChange } = $props();
</script>
<column {id} role="radiogroup" gap={4}>
  {#each options as opt}<button id={id ? `${id}-${opt.value}` : undefined} role="radio" selected={value === opt.value} onclick={() => onValueChange?.(opt.value)}>{(value === opt.value ? "(o) " : "( ) ") + opt.label}</button>{/each}
</column>

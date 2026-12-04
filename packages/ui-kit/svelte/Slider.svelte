<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  let { id, value = 50, min = 0, max = 100, step = 5, onValueChange } = $props();
</script>
<row {id} role="slider" {value} gap={6}>
  <button onclick={() => onValueChange?.(Math.max(min, Number(value) - step))}>-</button>
  <label>{String(value)}</label>
  <button onclick={() => onValueChange?.(Math.min(max, Number(value) + step))}>+</button>
</row>

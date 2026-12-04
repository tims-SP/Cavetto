<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import Button from "./Button.svelte";
  let { id, page = 1, totalPages = 1, onPageChange } = $props();
</script>
<row {id} role="navigation" gap={6}>
  <Button size="sm" label="Prev" onclick={() => onPageChange?.(Math.max(1, page - 1))} />
  <label>{`Page ${page} / ${totalPages}`}</label>
  <Button size="sm" label="Next" onclick={() => onPageChange?.(Math.min(totalPages, page + 1))} />
</row>

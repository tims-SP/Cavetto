<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import Button from "./Button.svelte";
  let { id, items = [], index = 0, onIndexChange } = $props();
  let idx = $derived(Math.max(0, Math.min(items.length - 1, index)));
</script>
<row {id} gap={8} align="center">
  <Button size="sm" label="Prev" onclick={() => onIndexChange?.(Math.max(0, idx - 1))} />
  <panel flex={1}><label>{String(items[idx] ?? "")}</label></panel>
  <Button size="sm" label="Next" onclick={() => onIndexChange?.(Math.min(items.length - 1, idx + 1))} />
</row>

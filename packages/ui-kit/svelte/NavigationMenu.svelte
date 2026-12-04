<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import Button from "./Button.svelte";
  let { id, items = [], onNavigate } = $props();
</script>
<row {id} role="navigation" gap={8}>{#each items as it}<Button variant="ghost" size="sm" label={it.label} onclick={() => onNavigate?.(it.href)} />{/each}</row>

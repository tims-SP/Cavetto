<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import Button from "./Button.svelte";
  let { id, open = false, anchorRef, items = [], onOpenChange, children } = $props();
</script>
{#if open}
  <overlay-scope {id} overlayScope="menu" {anchorRef} open={true} ondismiss={() => onOpenChange?.(false)}>
    <column gap={4}>
      {#each items as it}<Button variant="ghost" size="sm" label={it.label} onclick={() => { it.onSelect?.(); onOpenChange?.(false); }} />{/each}
      {@render children?.()}
    </column>
  </overlay-scope>
{/if}

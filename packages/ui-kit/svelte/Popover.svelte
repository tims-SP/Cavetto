<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  let { id, open = false, anchorRef, onOpenChange, children } = $props();
</script>
{#if open}<overlay-scope {id} overlayScope="popover" {anchorRef} open={true} ondismiss={() => onOpenChange?.(false)}>{@render children?.()}</overlay-scope>{/if}

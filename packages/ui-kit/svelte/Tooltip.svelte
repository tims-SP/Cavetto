<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  let { id, open = false, anchorRef, content = "", onOpenChange, children } = $props();
</script>
<column>{@render children?.()}{#if open}<overlay-scope {id} overlayScope="tooltip" {anchorRef} open={true} ondismiss={() => onOpenChange?.(false)}><label fontSize={11}>{content}</label></overlay-scope>{/if}</column>

<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>let { id, open = false, onOpenChange, children } = $props();</script>
{#if open}<overlay-scope {id} overlayScope="drawer" modal={true} open={true} ondismiss={() => onOpenChange?.(false)}><column gap={8} width={320}>{@render children?.()}</column></overlay-scope>{/if}

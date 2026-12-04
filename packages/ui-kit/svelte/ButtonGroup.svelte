<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>let { id, children } = $props();</script>
<row {id} role="group" gap={2}>{@render children?.()}</row>

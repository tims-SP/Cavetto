<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>let { id, dir = "column", children } = $props();</script>
<panel {id} direction={dir}>{@render children?.()}</panel>

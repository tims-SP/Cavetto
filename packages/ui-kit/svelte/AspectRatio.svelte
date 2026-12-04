<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>let { id, width = 240, ratio = 16/9, children } = $props();</script>
<panel {id} {width} height={Math.round(width / ratio)} clip={true}>{@render children?.()}</panel>

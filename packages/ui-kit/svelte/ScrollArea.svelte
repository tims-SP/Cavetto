<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>let { id, height = 240, width, children } = $props();</script>
<scroll {id} {height} {width}>{@render children?.()}</scroll>

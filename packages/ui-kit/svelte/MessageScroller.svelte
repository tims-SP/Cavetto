<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>let { id, height = 240, children } = $props();</script>
<scroll {id} {height}>{@render children?.()}</scroll>

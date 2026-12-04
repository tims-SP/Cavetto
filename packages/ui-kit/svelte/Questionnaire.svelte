<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>let { id, title, children } = $props();</script>
<column {id} role="form" gap={8}>{#if title}<label fontWeight="bold">{title}</label>{/if}{@render children?.()}</column>

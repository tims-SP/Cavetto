<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>let { id, split = 1, left, right } = $props();</script>
<row {id} gap={4}><panel flex={split}>{@render left?.()}</panel><divider /><panel flex={1}>{@render right?.()}</panel></row>

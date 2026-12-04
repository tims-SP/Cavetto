<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>let { id, spans = [] } = $props();</script>
<column {id} gap={4}>{#each spans as sp}<row gap={6} padding={4}><label fontWeight="semibold">{sp.name}</label><label fontSize={11}>{sp.status}</label></row>{/each}</column>

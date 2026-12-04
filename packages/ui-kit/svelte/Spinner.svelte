<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>let { id, label = "Loading..." } = $props();</script>
<label {id} role="status" busy={true}>{label}</label>

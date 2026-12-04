<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>let { id, label = "", onclick, children } = $props();</script>
<row {id} padding={8} gap={8} {onclick}>{#if children}{@render children()}{:else}<label>{label}</label>{/if}</row>

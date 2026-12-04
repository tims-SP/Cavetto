<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>let { id, items = [] } = $props();</script>
<row {id} role="navigation" name="Breadcrumb" gap={4}>
  {#each items as it, idx}<row gap={4}>{#if idx > 0}<label>/</label>{/if}<label>{it.label ?? it}</label></row>{/each}
</row>

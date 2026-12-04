<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>let { id, title = "Empty", description, children } = $props();</script>
<column {id} padding={16} align="center" justify="center" gap={8}>
  <label fontWeight="semibold">{title}</label>
  {#if description}<label fontSize={12}>{description}</label>{/if}
  {@render children?.()}
</column>

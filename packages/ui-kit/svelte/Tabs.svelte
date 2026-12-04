<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import { themes } from "../tokens.js";
  let { id, items = [], value, onValueChange, children } = $props();
  let active = $derived(value ?? items[0]?.value);
</script>
<column {id} gap={6}>
  <row role="tablist" gap={4}>
    {#each items as it}<button role="tab" selected={active === it.value} background={active === it.value ? themes.dark.primary : themes.dark.secondary} onclick={() => onValueChange?.(it.value)}>{it.label}</button>{/each}
  </row>
  {@render children?.()}
</column>

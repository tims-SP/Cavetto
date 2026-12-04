<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import { resolveCardRecipe, themes, scales } from "../tokens.js";
  let { id, title, description, theme = "dark", children } = $props();
  let r = $derived(resolveCardRecipe(theme));
  let t = $derived(themes[theme] || themes.dark);
</script>
<column {id} role="region" background={r.background} color={r.color} borderColor={r.borderColor} borderWidth={r.borderWidth} radius={r.radius} padding={r.padding} gap={r.gap}>
  {#if title}<label fontSize={scales.fontSize.lg} fontWeight="semibold">{title}</label>{/if}
  {#if description}<label fontSize={scales.fontSize.xs} color={t.mutedForeground}>{description}</label>{/if}
  {@render children?.()}
</column>

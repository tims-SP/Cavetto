<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import { themes, scales } from "../tokens.js";
  let { id, variant = "default", theme = "dark", title, children } = $props();
  let t = $derived(themes[theme] || themes.dark);
</script>
<column {id} role="alert" borderColor={variant === "destructive" ? t.destructive : t.border} borderWidth={1} radius={scales.radius.md} padding={scales.spacing[3]} background={t.card}>
  {#if title}<label fontWeight="semibold">{title}</label>{/if}
  {@render children?.()}
</column>

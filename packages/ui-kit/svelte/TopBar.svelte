<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import { themes, scales } from "../tokens.js";
  let { id, title = "Screen", subtitle, canGoBack = false, backLabel = "Back", onBack, rightAction, theme = "dark", children } = $props();
  let t = $derived(themes[theme] || themes.dark);
</script>
<row {id} role="banner" height={46} padding={[6, 12, 6, 12]} gap={10} align="center" justify="between" background={t.card} borderColor={t.border} borderWidth={1} radius={scales.radius.md}>
  <row gap={8} align="center">
    {#if canGoBack}<button id={id ? `${id}-back` : undefined} onclick={() => onBack?.()}>{backLabel}</button>{/if}
    <column gap={1}>
      <label fontSize={14} fontWeight="semibold">{title}</label>
      {#if subtitle}<label fontSize={11} color={t.mutedForeground}>{subtitle}</label>{/if}
    </column>
  </row>
  <row gap={6} align="center">
    {#if rightAction}{@render rightAction()}{/if}
    {@render children?.()}
  </row>
</row>

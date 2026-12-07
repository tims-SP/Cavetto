<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import { themes, scales } from "../tokens.js";
  let { id, leftText, rightText, status = "Ready", items = [], theme = "dark", children } = $props();
  let t = $derived(themes[theme] || themes.dark);
</script>
<row {id} role="status" height={28} padding={[4, 10, 4, 10]} gap={12} align="center" justify="between" background={t.muted} borderColor={t.border} borderWidth={1} radius={scales.radius.sm}>
  <row gap={8} align="center">
    <label fontSize={11} color={t.mutedForeground}>{leftText ?? status}</label>
    {@render children?.()}
  </row>
  <row gap={8} align="center">
    {#each items as it}<label fontSize={11} color={t.mutedForeground}>{typeof it === "string" ? it : `${it.label}: ${it.value}`}</label>{/each}
    {#if rightText}<label fontSize={11} color={t.mutedForeground}>{rightText}</label>{/if}
  </row>
</row>

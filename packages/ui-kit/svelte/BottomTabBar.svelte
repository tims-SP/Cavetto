<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import { themes, scales } from "../tokens.js";
  let { id, items = [], activeId, onChange, theme = "dark" } = $props();
  let t = $derived(themes[theme] || themes.dark);
</script>
<row {id} role="tablist" height={48} padding={[4, 8, 4, 8]} gap={6} align="center" justify="around" background={t.card} borderColor={t.border} borderWidth={1} radius={scales.radius.md}>
  {#each items as it}
    <button
      id={id ? `${id}-${it.id}` : undefined}
      role="tab"
      selected={activeId === it.id}
      flex={1}
      background={activeId === it.id ? t.primary : t.secondary}
      color={activeId === it.id ? t.primaryForeground : t.secondaryForeground}
      onclick={() => onChange?.(it.id)}
    >{it.badge != null ? `${it.label} (${it.badge})` : it.label}</button>
  {/each}
</row>

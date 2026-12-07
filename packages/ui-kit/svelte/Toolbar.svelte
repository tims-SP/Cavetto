<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import { themes, scales } from "../tokens.js";
  let { id, items = [], orientation = "horizontal", theme = "dark", children } = $props();
  let t = $derived(themes[theme] || themes.dark);
</script>
<row {id} role="toolbar" direction={orientation === "vertical" ? "column" : "row"} gap={6} padding={6} radius={scales.radius.md} background={t.muted} borderColor={t.border} borderWidth={1} align="center">
  {#each items as it}
    <button id={it.id} selected={!!it.active} disabled={!!it.disabled} onclick={() => !it.disabled && it.onSelect?.(it)}>{it.label}</button>
  {/each}
  {@render children?.()}
</row>

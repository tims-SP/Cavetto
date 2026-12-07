<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import { themes, scales } from "../tokens.js";
  let { id, items = [], selectedId, expandedIds = [], onSelect, onToggle, theme = "dark" } = $props();
  let t = $derived(themes[theme] || themes.dark);
  function flatten(list, expanded, depth = 0, out = []) {
    for (const item of list || []) {
      const hasKids = Array.isArray(item.children) && item.children.length > 0;
      const isExp = expanded.has(item.id);
      out.push({ item, depth, hasKids, isExp });
      if (hasKids && isExp) flatten(item.children, expanded, depth + 1, out);
    }
    return out;
  }
  let rows = $derived(flatten(items, new Set(expandedIds)));
</script>
<column {id} role="tree" gap={2} padding={6} background={t.card} borderColor={t.border} borderWidth={1} radius={scales.radius.md}>
  {#each rows as row}
    <row id={id ? `${id}-row-${row.item.id}` : undefined} padding={[2, 6, 2, 6 + row.depth * 14]} gap={4} align="center">
      {#if row.hasKids}<button id={id ? `${id}-toggle-${row.item.id}` : undefined} onclick={() => onToggle?.(row.item.id)}>{row.isExp ? "v" : ">"}</button>{/if}
      <button id={id ? `${id}-item-${row.item.id}` : undefined} role="treeitem" selected={selectedId === row.item.id} onclick={() => onSelect?.(row.item.id)}>{row.item.label}</button>
    </row>
  {/each}
</column>

<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import { themes } from "../tokens.js";
  import Button from "./Button.svelte";
  let { id, columns = [], rows = [], onSort } = $props();
</script>
<column {id} role="grid" gap={4}>
  <row background={themes.dark.secondary} padding={6} gap={8}>{#each columns as c}<Button variant="ghost" size="sm" label={c.header} onclick={() => onSort?.(c.key)} />{/each}</row>
  <virtual-list id={id ? `${id}-vlist` : undefined} itemCount={rows.length} itemHeight={28}>
    {#each rows as r, i}<row id={r.id ? String(r.id) : `row-${i}`} padding={4} gap={8}>{#each columns as c}<label flex={1}>{String(r[c.key] ?? "")}</label>{/each}</row>{/each}
  </virtual-list>
</column>

<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import { themes } from "../tokens.js";
  let { id, columns = [], rows = [] } = $props();
</script>
<column {id} role="table" borderColor={themes.dark.border} borderWidth={1} radius={6}>
  <row background={themes.dark.secondary} padding={6} gap={8}>{#each columns as c}<label fontWeight="bold" flex={1}>{c.header}</label>{/each}</row>
  {#each rows as r}<row padding={6} gap={8}>{#each columns as c}<label flex={1}>{String(r[c.key] ?? "")}</label>{/each}</row>{/each}
</column>

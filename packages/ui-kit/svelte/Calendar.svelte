<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import { themes } from "../tokens.js";
  import Button from "./Button.svelte";
  let { id, monthLabel = "December 2026", selectedDay, onSelectDay } = $props();
</script>
<column {id} gap={4} padding={8} borderColor={themes.dark.border} borderWidth={1} radius={6}>
  <label fontWeight="semibold">{monthLabel}</label>
  <row gap={2}>{#each [1,2,3,4,5,6,7] as d}<Button size="sm" variant={selectedDay === d ? "default" : "outline"} label={String(d)} onclick={() => onSelectDay?.(d)} />{/each}</row>
</column>

<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import { themes } from "../tokens.js";
  import Button from "./Button.svelte";
  let { id, items = [], placeholder = "Type a command..." } = $props();
  let search = $state("");
  let filtered = $derived(items.filter((it) => it.label.toLowerCase().includes(search.toLowerCase())));
</script>
<column {id} role="listbox" gap={6} borderColor={themes.dark.border} borderWidth={1} radius={8} padding={8}>
  <input value={search} {placeholder} oninput={(ev) => search = ev.value ?? ev.text ?? ""} />
  <scroll maxHeight={180}>{#each filtered as it}<Button variant="ghost" label={it.label} onclick={() => it.onSelect?.()} />{/each}</scroll>
</column>

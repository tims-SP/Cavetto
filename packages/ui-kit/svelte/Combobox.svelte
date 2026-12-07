<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import Select from "./Select.svelte";
  let { id, options = [], value, placeholder = "Filter...", onValueChange } = $props();
  let query = $state("");
  let filtered = $derived(options.filter((o) => o.label.toLowerCase().includes(query.toLowerCase())));
</script>
<column {id} gap={4}>
  <input value={query} {placeholder} oninput={(ev) => query = ev.value ?? ev.text ?? ""} />
  <Select id={id ? `${id}-select` : undefined} options={filtered} {value} {onValueChange} />
</column>

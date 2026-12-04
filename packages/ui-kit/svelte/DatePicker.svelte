<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import Calendar from "./Calendar.svelte";
  let { id, value, onChange } = $props();
</script>
<column {id} gap={4}><label>{value ? `Selected Day: ${value}` : "Pick a date"}</label><Calendar selectedDay={value} onSelectDay={onChange} /></column>

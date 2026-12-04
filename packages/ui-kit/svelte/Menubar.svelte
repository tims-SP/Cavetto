<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import Button from "./Button.svelte";
  let { id, menus = [] } = $props();
</script>
<row {id} role="menubar" gap={6}>{#each menus as m}<Button variant="ghost" size="sm" label={m.label} onclick={m.onSelect} />{/each}</row>

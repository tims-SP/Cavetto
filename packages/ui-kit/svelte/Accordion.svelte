<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import Collapsible from "./Collapsible.svelte";
  let { id, items = [], defaultValue = null } = $props();
  let openKey = $state(defaultValue);
</script>
<column {id} gap={4}>
  {#each items as it}<Collapsible title={it.title} open={openKey === it.value} onOpenChange={(n) => openKey = n ? it.value : null}><label>{it.content ?? ""}</label></Collapsible>{/each}
</column>

<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import Dialog from "./Dialog.svelte";
  let props = $props();
</script>
<Dialog {...props} id={props.id || "alert-dialog"} />

<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import Button from "./Button.svelte";
  let { id, title = "Toggle", open, onOpenChange, children } = $props();
  let internal = $state(false);
  let isOpen = $derived(open ?? internal);
</script>
<column {id} gap={4}>
  <Button variant="ghost" label={title} onclick={() => { const n = !isOpen; internal = n; onOpenChange?.(n); }} />
  {#if isOpen}{@render children?.()}{/if}
</column>

<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import Button from "./Button.svelte";
  let { id, options = [], value, placeholder = "Select...", onValueChange } = $props();
  let open = $state(false);
  let currentLabel = $derived(options.find((o) => o.value === value)?.label || placeholder);
</script>
<column {id} gap={2}>
  <Button id={id ? `${id}-trigger` : undefined} label={currentLabel} onclick={() => open = !open} />
  {#if open}
    <overlay-scope overlayScope="menu" anchorRef={id ? `${id}-trigger` : undefined} open={true} ondismiss={() => open = false}>
      <column gap={2}>{#each options as opt}<Button variant="ghost" label={opt.label} onclick={() => { onValueChange?.(opt.value); open = false; }} />{/each}</column>
    </overlay-scope>
  {/if}
</column>

<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import Button from "./Button.svelte";
  let { id, label = "Attach File", fileName, onPick } = $props();
</script>
<row {id} gap={6} align="center"><Button size="sm" variant="outline" {label} onclick={() => onPick?.()} />{#if fileName}<label fontSize={12}>{fileName}</label>{/if}</row>

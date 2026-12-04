<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import { themes } from "../tokens.js";
  import Label from "./Label.svelte";
  let { id, label, description, error, children } = $props();
</script>
<column {id} gap={4}>
  {#if label}<Label text={label} />{/if}
  {@render children?.()}
  {#if description}<label fontSize={11} color={themes.dark.mutedForeground}>{description}</label>{/if}
  {#if error}<label fontSize={11} color={themes.dark.destructive}>{error}</label>{/if}
</column>

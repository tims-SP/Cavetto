<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import { scales } from "../tokens.js";
  let { id, text = "", children } = $props();
</script>
<label {id} fontSize={scales.fontSize.sm} fontWeight="medium">{#if children}{@render children()}{:else}{text}{/if}</label>

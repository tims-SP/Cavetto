<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import { themes } from "../tokens.js";
  let { id, text = "", children } = $props();
</script>
<column {id} padding={10} radius={10} background={themes.dark.card}>{#if children}{@render children()}{:else}<label>{text}</label>{/if}</column>

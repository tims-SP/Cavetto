<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import { themes } from "../tokens.js";
  let { id, label = "", children } = $props();
</script>
<panel {id} background={themes.dark.secondary} borderColor={themes.dark.border} borderWidth={1} radius={4} padding={4}><label fontSize={11}>{#if children}{@render children()}{:else}{label}{/if}</label></panel>

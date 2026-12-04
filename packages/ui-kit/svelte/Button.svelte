<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import { resolveButtonRecipe } from "../tokens.js";
  let { id, testId, variant = "default", size = "md", theme = "dark", label = "Button", disabled = false, onclick, children } = $props();
  let r = $derived(resolveButtonRecipe({ variant, size, theme }));
</script>
<button {id} {testId} role="button" {label} {disabled} background={r.background} color={r.color} borderColor={r.borderColor} borderWidth={r.borderWidth} padding={r.padding} fontSize={r.fontSize} radius={r.radius} onclick={(ev) => !disabled && onclick?.(ev)}>{#if children}{@render children()}{:else}{label}{/if}</button>

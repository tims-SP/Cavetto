<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import { themes, scales } from "../tokens.js";
  let { id, variant = "default", theme = "dark", label = "", children } = $props();
  let t = $derived(themes[theme] || themes.dark);
  let bg = $derived(variant === "destructive" ? t.destructive : variant === "secondary" ? t.secondary : t.primary);
</script>
<panel {id} role="status" background={bg} color={t.primaryForeground} radius={scales.radius.full} padding={4} fontSize={scales.fontSize.xs}><label>{#if children}{@render children()}{:else}{label}{/if}</label></panel>

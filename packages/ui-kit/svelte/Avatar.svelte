<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import { themes } from "../tokens.js";
  let { id, size = 36, src, alt = "avatar", fit = "cover", fallback = "?", theme = "dark" } = $props();
  let t = $derived(themes[theme] || themes.dark);
</script>
<panel {id} width={size} height={size} radius={9999} clip={true} background={t.secondary} align="center" justify="center">
  {#if src}<image {src} {alt} {fit} width={size} height={size} radius={9999} />{:else}<label>{fallback}</label>{/if}
</panel>

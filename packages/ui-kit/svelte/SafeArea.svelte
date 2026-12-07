<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import { themes, scales } from "../tokens.js";
  let { id, top = 12, bottom = 12, left = 12, right = 12, width, height, background, theme = "dark", children } = $props();
  let t = $derived(themes[theme] || themes.dark);
</script>
<column {id} role="region" {width} {height} padding={[top, right, bottom, left]} background={background ?? t.background} borderColor={t.border} borderWidth={1} radius={scales.radius.lg} gap={8}>
  {@render children?.()}
</column>

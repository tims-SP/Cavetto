<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import { themes } from "../tokens.js";
  let { id, value = 50, min = 0, max = 100, step = 5, theme = "dark", onValueChange } = $props();
  let t = $derived(themes[theme] || themes.dark);
  let clamped = $derived(Math.max(min, Math.min(max, Number(value))));
  let pct = $derived(Math.max(0, Math.min(100, ((clamped - min) / Math.max(1, max - min)) * 100)));
</script>
<row {id} role="slider" value={clamped} gap={8} align="center">
  <button id={id ? `${id}-dec` : undefined} onclick={() => onValueChange?.(Math.max(min, clamped - step))}>-</button>
  <row width={120} height={14} align="center" position="relative">
    <panel width={120} height={6} radius={9999} background={t.secondary} overflow="hidden">
      <panel width={Math.max(4, Math.round(pct * 1.2))} height={6} radius={9999} background={t.primary} />
    </panel>
    <panel position="absolute" left={Math.max(0, Math.min(108, Math.round(pct * 1.08)))} top={1} width={12} height={12} radius={9999} background={t.foreground} borderColor={t.primary} borderWidth={2} />
  </row>
  <label>{String(clamped)}</label>
  <button id={id ? `${id}-inc` : undefined} onclick={() => onValueChange?.(Math.min(max, clamped + step))}>+</button>
</row>

<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import { themes, scales } from "../tokens.js";
  let { id, orientation = "horizontal", ratio = 0.4, minPaneWidth = 140, width = "100%", height = 140, theme = "dark", left, right, onRatioChange } = $props();
  let t = $derived(themes[theme] || themes.dark);
  let r = $derived(Math.max(0.15, Math.min(0.85, Number(ratio))));
  let isVert = $derived(orientation === "vertical");
</script>
<panel {id} direction={isVert ? "column" : "row"} gap={6} {width} minHeight={height}>
  <panel id={id ? `${id}-primary` : undefined} flex={r} minWidth={isVert ? undefined : minPaneWidth} background={t.card} borderColor={t.border} borderWidth={1} radius={scales.radius.md} padding={8}>
    {#if left}{@render left()}{/if}
  </panel>
  <row id={id ? `${id}-splitter` : undefined} role="separator" direction={isVert ? "row" : "column"} gap={4} align="center" justify="center">
    {#if onRatioChange}<button id={id ? `${id}-shrink-btn` : undefined} onclick={() => onRatioChange?.(Math.max(0.2, Math.round((r - 0.1) * 100) / 100))}>-</button>{/if}
    <divider />
    {#if onRatioChange}<button id={id ? `${id}-grow-btn` : undefined} onclick={() => onRatioChange?.(Math.min(0.8, Math.round((r + 0.1) * 100) / 100))}>+</button>{/if}
  </row>
  <panel id={id ? `${id}-secondary` : undefined} flex={Math.max(0.15, 1 - r)} minWidth={isVert ? undefined : minPaneWidth} background={t.card} borderColor={t.border} borderWidth={1} radius={scales.radius.md} padding={8}>
    {#if right}{@render right()}{/if}
  </panel>
</panel>

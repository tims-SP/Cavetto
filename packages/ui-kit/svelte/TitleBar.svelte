<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import { themes, scales } from "../tokens.js";
  let { id, title = "Cavetto Window", subtitle, showControls = false, onMinimize, onMaximize, onClose, theme = "dark", leading, actions, children } = $props();
  let t = $derived(themes[theme] || themes.dark);
</script>
<row {id} role="banner" height={40} padding={[6, 12, 6, 12]} gap={10} align="center" justify="between" background={t.card} borderColor={t.border} borderWidth={1} radius={scales.radius.md}>
  <row gap={8} align="center">
    {#if leading}{@render leading()}{/if}
    <column gap={1}>
      <label fontSize={13} fontWeight="semibold">{title}</label>
      {#if subtitle}<label fontSize={11} color={t.mutedForeground}>{subtitle}</label>{/if}
    </column>
  </row>
  <row gap={6} align="center">
    {@render children?.()}
    {#if actions}{@render actions()}{/if}
    {#if showControls || onMinimize || onMaximize || onClose}
      <row gap={4}>
        {#if onMinimize}<button id={id ? `${id}-min-btn` : undefined} onclick={() => onMinimize?.()}>_</button>{/if}
        {#if onMaximize}<button id={id ? `${id}-max-btn` : undefined} onclick={() => onMaximize?.()}>[]</button>{/if}
        {#if onClose}<button id={id ? `${id}-close-btn` : undefined} onclick={() => onClose?.()}>x</button>{/if}
      </row>
    {/if}
  </row>
</row>

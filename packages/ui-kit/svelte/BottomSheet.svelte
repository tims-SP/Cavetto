<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import { themes } from "../tokens.js";
  let { id, open = false, title = "Sheet", description, snapHeight = 200, onOpenChange, theme = "dark", children } = $props();
  let t = $derived(themes[theme] || themes.dark);
</script>
<column id={id ? `${id}-root` : undefined}>
  {#if open}
    <overlay-scope {id} overlayScope="sheet" modal={true} open={true} dismissOnEscape={true} dismissOnOutside={true} exitDurationMs={180} exitOffsetY={24} ondismiss={() => onOpenChange?.(false)}>
      <column gap={8} padding={12} minWidth={320} minHeight={snapHeight}>
        <row justify="center"><panel width={40} height={4} radius={9999} background={t.border} /></row>
        <row justify="between" align="center">
          <label fontSize={15} fontWeight="semibold">{title}</label>
          <button id={id ? `${id}-close` : undefined} onclick={() => onOpenChange?.(false)}>Close</button>
        </row>
        {#if description}<label fontSize={12} color={t.mutedForeground}>{description}</label>{/if}
        {@render children?.()}
      </column>
    </overlay-scope>
  {/if}
</column>

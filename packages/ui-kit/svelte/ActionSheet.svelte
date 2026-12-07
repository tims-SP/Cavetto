<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import { themes } from "../tokens.js";
  let { id, open = false, title, description, actions = [], cancelLabel = "Cancel", onOpenChange, theme = "dark" } = $props();
  let t = $derived(themes[theme] || themes.dark);
</script>
<column id={id ? `${id}-root` : undefined}>
  {#if open}
    <overlay-scope {id} overlayScope="sheet" modal={true} open={true} dismissOnEscape={true} dismissOnOutside={true} exitDurationMs={180} exitOffsetY={18} ondismiss={() => onOpenChange?.(false)}>
      <column gap={8} padding={12} minWidth={280}>
        {#if title}<label fontSize={15} fontWeight="semibold">{title}</label>{/if}
        {#if description}<label fontSize={12} color={t.mutedForeground}>{description}</label>{/if}
        <column gap={6}>
          {#each actions as act, idx}
            <button
              id={act.id || (id ? `${id}-action-${idx}` : undefined)}
              background={act.variant === "destructive" ? t.destructive : t.secondary}
              color={act.variant === "destructive" ? t.destructiveForeground : t.secondaryForeground}
              onclick={() => { act.onSelect?.(); if (act.closeOnSelect !== false) onOpenChange?.(false); }}
            >{act.label}</button>
          {/each}
        </column>
        <button id={id ? `${id}-cancel` : undefined} onclick={() => onOpenChange?.(false)}>{cancelLabel}</button>
      </column>
    </overlay-scope>
  {/if}
</column>

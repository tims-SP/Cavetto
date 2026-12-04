<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import { themes } from "../tokens.js";
  let { id, open = false, title, description, onOpenChange, children } = $props();
</script>
<column id={id ? `${id}-root` : undefined}>
  {#if open}
    <overlay-scope {id} overlayScope="modal" modal={true} open={true} ondismiss={() => onOpenChange?.(false)}>
      <column gap={8} padding={8}>
        {#if title}<label fontSize={16} fontWeight="bold">{title}</label>{/if}
        {#if description}<label fontSize={12} color={themes.dark.mutedForeground}>{description}</label>{/if}
        {@render children?.()}
      </column>
    </overlay-scope>
  {/if}
</column>

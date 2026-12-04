<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import { themes, scales } from "../tokens.js";
  let { id, open = true, title, description } = $props();
</script>
{#if open !== false}
  <overlay-scope {id} overlayScope="toast" modal={false} open={true}>
    <row gap={8} padding={8} radius={scales.radius.md} background={themes.dark.card} borderColor={themes.dark.border} borderWidth={1}>
      <column gap={2}>{#if title}<label fontWeight="semibold">{title}</label>{/if}{#if description}<label fontSize={12}>{description}</label>{/if}</column>
    </row>
  </overlay-scope>
{/if}

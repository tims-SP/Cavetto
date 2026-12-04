<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import { themes } from "../tokens.js";
  let { id, value = 0, width = 200 } = $props();
  let pct = $derived(Math.max(0, Math.min(100, Number(value || 0))));
</script>
<panel {id} role="progressbar" value={pct} {width} height={8} radius={4} background={themes.dark.secondary}>
  <panel width={pct + "%"} height={8} radius={4} background={themes.dark.primary} />
</panel>

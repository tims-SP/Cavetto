<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  let { id, testId, label, checked = false, disabled = false, onCheckedChange } = $props();
</script>
<switch {id} {testId} role="switch" {label} {checked} {disabled} onchange={(ev) => onCheckedChange?.(ev.checked ?? !checked)} onclick={() => onCheckedChange?.(!checked)} />

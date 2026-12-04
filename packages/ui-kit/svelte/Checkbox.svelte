<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  let { id, testId, label, checked = false, disabled = false, onCheckedChange } = $props();
</script>
<checkbox {id} {testId} role="checkbox" {label} {checked} {disabled} onchange={(ev) => onCheckedChange?.(ev.checked ?? !checked)} onclick={() => onCheckedChange?.(!checked)} />

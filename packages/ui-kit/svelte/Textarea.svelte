<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  let { id, testId, value = "", placeholder = "", disabled = false, height = 80, oninput } = $props();
</script>
<textarea {id} {testId} role="textbox" {value} {placeholder} {disabled} {height} oninput={(ev) => oninput?.(ev.value ?? ev.text ?? "")} />

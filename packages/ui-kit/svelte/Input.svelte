<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  let { id, testId, name, value = "", placeholder = "", disabled = false, readOnly = false, invalid = false, oninput, onchange } = $props();
</script>
<input {id} {testId} role="textbox" name={name || placeholder} {value} {placeholder} {disabled} {readOnly} {invalid} oninput={(ev) => oninput?.(ev.value ?? ev.text ?? "")} onchange={(ev) => onchange?.(ev.value ?? ev.text ?? "")} />

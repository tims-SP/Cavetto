<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import Input from "./Input.svelte";
  let { id, value = "", maxLength = 6, placeholder = "000000", onChange } = $props();
</script>
<Input {id} {value} {placeholder} oninput={(v) => onChange?.(String(v).slice(0, maxLength))} />

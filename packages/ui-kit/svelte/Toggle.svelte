<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import Button from "./Button.svelte";
  let { id, pressed = false, label = "Toggle", onPressedChange, children } = $props();
</script>
<Button {id} variant={pressed ? "default" : "outline"} {label} onclick={() => onPressedChange?.(!pressed)}>{@render children?.()}</Button>

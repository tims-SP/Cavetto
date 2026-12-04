<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  let { id, variant = "p", text = "", children } = $props();
  const sizes = { h1: 24, h2: 20, h3: 16, p: 14, muted: 12 };
</script>
<label {id} fontSize={sizes[variant] || 14} fontWeight={variant.startsWith("h") ? "bold" : "normal"}>{#if children}{@render children()}{:else}{text}{/if}</label>

<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  let { id, values = [24, 52, 38, 76, 61] } = $props();
  let cmds = $derived(values.map((v, i) => ({ kind: "rect", x: 12 + i * 38, y: Math.max(8, 130 - v), w: 26, h: Math.min(122, v), color: { r: 0.51, g: 0.616, b: 0.537, a: 1.0 }, radius: 4 })));
</script>
<custom-paint {id} paintCommands={cmds} />

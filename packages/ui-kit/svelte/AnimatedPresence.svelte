<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import Transition from "./Transition.svelte";
  import { motion } from "../tokens.js";
  let { id, present = true, enterDuration = motion.duration.compact, easing, spring = motion.spring.snappy, groupId, padding, gap, children } = $props();
</script>
<Transition {id} show={present !== false} {enterDuration} {easing} {spring} {groupId} {padding} {gap}>
  {@render children?.()}
</Transition>

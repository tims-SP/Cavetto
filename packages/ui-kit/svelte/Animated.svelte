<svelte:options customRenderer="../../../renderers/svelte.js" />
<script>
  import { animateMount } from "./motionAction.js";
  import { motion } from "../tokens.js";
  let {
    id,
    prop = "opacity",
    channel,
    from = 0,
    to = 1,
    value,
    duration = motion.duration.compact,
    easing,
    spring = motion.spring.snappy,
    keyframes,
    interruption = "retarget_preserve_velocity",
    composition = "replace",
    priority = 0,
    delayMs = 0,
    repeatCount,
    autoReverse = false,
    declaredFallback,
    groupId,
    trackId,
    action = "start",
    width,
    height,
    padding,
    background,
    gradient,
    boxShadow,
    borderColor,
    borderWidth,
    radius,
    gap,
    position,
    top,
    left,
    children,
  } = $props();
  let ch = $derived(channel || prop);
  let animCfg = $derived({
    trackId: trackId || `${id || "animated"}-${ch}`,
    elementId: id,
    channel: ch,
    from,
    to: value ?? to,
    duration,
    easing,
    spring: easing ? null : spring,
    keyframes,
    interruption,
    composition,
    priority,
    delayMs,
    repeatCount,
    autoReverse,
    declaredFallback,
    groupId,
    action,
  });
</script>
<panel {id} motionGroup={groupId} {width} {height} {padding} {background} {gradient} {boxShadow} {borderColor} {borderWidth} {radius} {gap} {position} {top} {left} use:animateMount={animCfg}>
  {@render children?.()}
</panel>

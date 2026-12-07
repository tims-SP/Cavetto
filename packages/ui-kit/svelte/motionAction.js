import {
  emitMotion,
  evictMotionElement,
  registerMotionGroup,
  registerSharedElement,
} from "../../../shared/scene.js";

export function animateMount(node, cfg = {}) {
  const apply = (c) => {
    if (!c) return;
    queueMicrotask(() => {
      const ch = c.channel || c.prop || "opacity";
      emitMotion(node, {
        trackId: c.trackId || `${node.attrs?.id || "anim"}-${ch}`,
        elementId: node.attrs?.id || c.elementId,
        channel: ch,
        from: c.from ?? 0,
        to: c.to ?? 1,
        durationMs: c.duration ?? 220,
        easing: c.easing,
        spring: c.spring,
        keyframes: c.keyframes,
        interruption: c.interruption ?? "retarget_preserve_velocity",
        composition: c.composition ?? "replace",
        priority: c.priority ?? 0,
        delayMs: c.delayMs ?? 0,
        repeatCount: c.repeatCount,
        autoReverse: c.autoReverse,
        declaredFallback: c.declaredFallback,
        groupId: c.groupId,
        actionOp: c.action,
      });
    });
  };
  apply(cfg);
  return {
    update(nextCfg) {
      apply(nextCfg);
    },
  };
}

export function sharedElementMount(node, cfg = {}) {
  const elId = cfg.elementId || node.attrs?.id || `shared-${cfg.sharedId || "item"}`;
  queueMicrotask(() => {
    registerSharedElement(node, {
      sharedId: cfg.sharedId,
      elementId: elId,
      proxyKind: cfg.proxyKind || "live_proxy",
      spring: cfg.spring || "smooth",
    });
  });
  return {
    destroy() {
      evictMotionElement(node, elId, "SharedElement unmounted");
    },
  };
}

export function motionGroupMount(_node, cfg = {}) {
  queueMicrotask(() => {
    registerMotionGroup({
      groupId: cfg.groupId || "motion-group",
      kind: cfg.mode === "sequence"
        ? { kind: "sequence" }
        : cfg.staggerMs
          ? { kind: "stagger", delay_ms: Number(cfg.staggerMs) }
          : { kind: "parallel" },
      trackIds: cfg.trackIds || [],
    });
  });
  return {};
}

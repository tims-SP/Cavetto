import { emitAnimation } from "../../../shared/scene.js";

export function animateMount(node, cfg = {}) {
  const apply = (c) => {
    if (!c) return;
    queueMicrotask(() => {
      emitAnimation(
        node,
        c.trackId || `${node.attrs?.id || "anim"}-${c.prop || "opacity"}`,
        c.prop || "opacity",
        c.from ?? 0,
        c.to ?? 1,
        c.duration ?? 220,
        c.easing ?? "ease-out",
        c.action ?? "start",
        c.spring ?? null
      );
    });
  };
  apply(cfg);
  return {
    update(nextCfg) {
      apply(nextCfg);
    },
  };
}

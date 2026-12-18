// Spec: docs/ui-kit/README.md, docs/design-system/TOKENS.md (CON-UI-KIT, CON-DESIGN-SYSTEM, CTR-UIK-ARCH-0.1, CTR-UIK-ADAPT-0.1)
import { createContext, createEffect, createMemo, onSettled, Show, useContext } from "solid-js";
import { motion } from "../tokens.js";
import {
  emitMotion,
  evictMotionElement,
  registerMotionGroup,
  registerSharedElement,
} from "../../../shared/scene.js";
import type { SceneNode } from "../../../shared/scene.js";

interface MotionStyleProps {
  id?: string | undefined;
  children?: unknown;
  width?: number | string | undefined;
  height?: number | string | undefined;
  padding?: number | undefined;
  gap?: number | undefined;
  background?: string | undefined;
  gradient?: unknown;
  boxShadow?: unknown;
  borderColor?: string | undefined;
  borderWidth?: number | undefined;
  radius?: number | undefined;
  position?: string | undefined;
  top?: number | undefined;
  left?: number | undefined;
  direction?: string | undefined;
}

interface MotionGroupProps extends MotionStyleProps {
  groupId?: string | undefined;
  mode?: string | undefined;
  staggerMs?: number | undefined;
  trackIds?: string[] | undefined;
}

interface SharedElementProps extends MotionStyleProps {
  sharedId?: string | undefined;
  autoTransition?: boolean | undefined;
  proxyKind?: string | undefined;
  spring?: unknown;
}

interface AnimatedProps extends MotionStyleProps {
  channel?: string | undefined;
  prop?: string | undefined;
  from?: number | undefined;
  to?: number | undefined;
  value?: number | undefined;
  trackId?: string | undefined;
  duration?: number | undefined;
  easing?: unknown;
  spring?: unknown;
  keyframes?: unknown;
  interruption?: string | undefined;
  composition?: string | undefined;
  priority?: number | undefined;
  delayMs?: number | undefined;
  repeatCount?: number | undefined;
  autoReverse?: boolean | undefined;
  declaredFallback?: unknown;
  groupId?: string | undefined;
  action?: string | undefined;
}

interface TransitionProps extends MotionStyleProps {
  show?: boolean | undefined;
  enterDuration?: number | undefined;
  easing?: unknown;
  spring?: unknown;
  groupId?: string | undefined;
}

interface AnimatedPresenceProps extends MotionStyleProps {
  present?: boolean | undefined;
  enterDuration?: number | undefined;
  easing?: unknown;
  spring?: unknown;
}

const MotionGroupContext = createContext<(() => string) | null>(null);

/** UI Kit primitive for the `MotionGroup` component. */
export function MotionGroup(props: MotionGroupProps) {
  const groupId = () => props.groupId || props.id || "motion-group";
  onSettled(() => {
    registerMotionGroup({
      groupId: groupId(),
      kind: props.mode === "sequence"
        ? { kind: "sequence" }
        : props.staggerMs
          ? { kind: "stagger", delay_ms: Number(props.staggerMs) }
          : { kind: "parallel" },
      trackIds: props.trackIds || [],
    });
  });

  return (
    <MotionGroupContext value={groupId}>
      <panel
        id={props.id}
        motionGroup={groupId()}
        width={props.width}
        height={props.height}
        padding={props.padding}
        gap={props.gap}
        direction={props.direction}
      >
        {props.children}
      </panel>
    </MotionGroupContext>
  );
}

/** UI Kit primitive for the `SharedElement` component. */
export function SharedElement(props: SharedElementProps) {
  let nodeRef: SceneNode | null = null;
  const groupId = useContext(MotionGroupContext);
  const elId = () => props.id || `shared-${props.sharedId || "item"}`;

  onSettled(() => {
    if (!nodeRef) return;
    const id = elId();
    registerSharedElement(nodeRef, {
      sharedId: props.sharedId,
      autoTransition: props.autoTransition,
      elementId: id,
      proxyKind: props.proxyKind || "live_proxy",
      spring: props.spring || motion.spring.smooth,
    });
    return () => {
      if (nodeRef) {
        evictMotionElement(nodeRef, id, "SharedElement unmounted");
      }
    };
  });

  return (
    <panel
      id={elId()}
      sharedId={props.sharedId}
      motionGroup={groupId?.() ?? null}
      ref={(el: SceneNode) => {
        nodeRef = el;
      }}
      width={props.width}
      height={props.height}
      padding={props.padding}
      background={props.background}
      gradient={props.gradient}
      boxShadow={props.boxShadow}
      borderColor={props.borderColor}
      borderWidth={props.borderWidth}
      radius={props.radius}
      gap={props.gap}
      position={props.position}
      top={props.top}
      left={props.left}
    >
      {props.children}
    </panel>
  );
}

/** UI Kit primitive for the `Animated` component. */
export function Animated(props: AnimatedProps) {
  let nodeRef: SceneNode | null = null;
  let lastVal: number | undefined;
  const groupId = useContext(MotionGroupContext);

  const emitForNode = (el: SceneNode, fromVal: unknown) => {
    const channel = props.channel || props.prop || "opacity";
    const target = props.value ?? props.to ?? 1;
    emitMotion(el, {
      trackId: props.trackId || `${props.id || "animated"}-${channel}`,
      elementId: props.id,
      channel,
      from: fromVal,
      to: target,
      durationMs: props.duration ?? motion.duration.compact,
      easing: props.easing,
      spring: props.spring ?? (props.easing ? null : motion.spring.snappy),
      keyframes: props.keyframes,
      interruption: props.interruption ?? "retarget_preserve_velocity",
      composition: props.composition ?? "replace",
      priority: props.priority ?? 0,
      delayMs: props.delayMs ?? 0,
      repeatCount: props.repeatCount,
      autoReverse: props.autoReverse,
      declaredFallback: props.declaredFallback,
      groupId: props.groupId ?? groupId?.() ?? null,
      actionOp: props.action,
    });
    lastVal = target;
  };

  onSettled(() => {
    if (nodeRef) {
      emitForNode(nodeRef, props.from ?? 0);
    }
  });

  const trackedAnimated = createMemo(
    () => [props.channel || props.prop || "opacity", props.value ?? props.to ?? 1, props.action] as const,
    { equals: (a, b) => a[0] === b[0] && a[1] === b[1] && a[2] === b[2] }
  );

  createEffect(
    trackedAnimated,
    () => {
      if (nodeRef) {
        emitForNode(nodeRef, props.from ?? lastVal ?? 0);
      }
    },
    { defer: true }
  );

  return (
    <panel
      id={props.id}
      motionGroup={groupId?.() ?? null}
      ref={(el: SceneNode) => {
        nodeRef = el;
      }}
      width={props.width}
      height={props.height}
      padding={props.padding}
      background={props.background}
      gradient={props.gradient}
      boxShadow={props.boxShadow}
      borderColor={props.borderColor}
      borderWidth={props.borderWidth}
      radius={props.radius}
      gap={props.gap}
      position={props.position}
      top={props.top}
      left={props.left}
    >
      {props.children}
    </panel>
  );
}

/** UI Kit primitive for the `Transition` component. */
export function Transition(props: TransitionProps) {
  const groupId = useContext(MotionGroupContext);
  const show = () => props.show !== false;
  const enterMs = () => Number(props.enterDuration ?? motion.duration.compact);
  let panelRef: SceneNode | null = null;
  return (
    <Show when={show()}>
      {(() => {
        onSettled(() => {
          if (!panelRef) return;
          emitMotion(panelRef, {
            trackId: `${props.id || "transition"}-enter-opacity`,
            elementId: props.id,
            channel: "opacity",
            from: 0,
            to: 1,
            durationMs: enterMs(),
            easing: props.easing || "ease_out",
            spring: props.spring,
            groupId: props.groupId ?? groupId?.() ?? null,
          });
        });
        return (
          <panel
            id={props.id}
            motionGroup={groupId?.() ?? null}
            padding={props.padding}
            gap={props.gap}
            ref={(el: SceneNode) => {
              panelRef = el;
            }}
          >
            {props.children}
          </panel>
        );
      })()}
    </Show>
  );
}

/** UI Kit primitive for the `AnimatedPresence` component. */
export function AnimatedPresence(props: AnimatedPresenceProps) {
  const present = () => props.present !== false;
  return (
    <Transition
      id={props.id}
      show={present()}
      enterDuration={props.enterDuration ?? motion.duration.compact}
      easing={props.easing}
      spring={props.spring ?? motion.spring.snappy}
      padding={props.padding}
      gap={props.gap}
    >
      {props.children}
    </Transition>
  );
}

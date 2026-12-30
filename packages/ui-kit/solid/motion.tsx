// Spec: docs/ui-kit/README.md, docs/design-system/TOKENS.md (CON-UI-KIT, CON-DESIGN-SYSTEM, CTR-UIK-ARCH-0.1, CTR-UIK-ADAPT-0.1)
import { createContext, createEffect, createMemo, onCleanup, onSettled, Show, useContext } from "solid-js";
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

// Preserve the initial settled order of shared endpoints. Later prop changes
// update the Scene declaration even while the owning JSX is detached.
function publishDeclaration<T>(read: () => T, publish: (value: T) => void) {
  const current = createMemo(read);
  onSettled(() => publish(current()));
  createEffect(current, publish, { defer: true });
}

const MotionGroupContext = createContext<(() => string) | null>(null);

/** UI Kit primitive for the `MotionGroup` component. */
export function MotionGroup(props: MotionGroupProps) {
  let nodeRef: SceneNode | null = null;
  const groupId = () => props.groupId || props.id || "motion-group";
  publishDeclaration(() => ({
    groupId: groupId(),
    kind: props.mode === "sequence"
      ? { kind: "sequence" }
      : props.staggerMs
        ? { kind: "stagger", delay_ms: Number(props.staggerMs) }
        : { kind: "parallel" },
    trackIds: props.trackIds || [],
  }), declaration => {
    if (nodeRef) registerMotionGroup({ node: nodeRef, ...declaration });
  });

  return (
    <MotionGroupContext value={groupId}>
      <panel
        id={props.id}
        motionGroup={groupId()}
        ref={(el: SceneNode) => { nodeRef = el; }}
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

  let registeredId: string | undefined;
  publishDeclaration(() => ({
    sharedId: props.sharedId,
    autoTransition: props.autoTransition,
    elementId: elId(),
    proxyKind: props.proxyKind || "live_proxy",
    spring: props.spring || motion.spring.smooth,
  }), declaration => {
    if (!nodeRef) return;
    // Opting out of automatic pairing must not evict an explicit transition.
    if (registeredId !== undefined && registeredId !== declaration.elementId) {
      evictMotionElement(nodeRef, registeredId, "SharedElement renamed");
    }
    registeredId = declaration.elementId;
    registerSharedElement(nodeRef, declaration);
  });
  onCleanup(() => {
    if (nodeRef && registeredId !== undefined) {
      evictMotionElement(nodeRef, registeredId, "SharedElement unmounted");
    }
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

  // Capture the complete command inside Solid's tracking scope. The effect
  // only submits its snapshot and never reads a reactive prop at commit time.
  const trackedAnimated = createMemo(() => {
    const channel = props.channel || props.prop || "opacity";
    return {
      trackId: props.trackId || (props.id ? `${props.id}-${channel}` : undefined),
      elementId: props.id,
      channel,
      from: props.from,
      to: props.value ?? props.to ?? 1,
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
    };
  }, {
    // Changing unrelated state must not restart an animation in progress.
    equals: (a, b) => a.trackId === b.trackId && a.elementId === b.elementId
      && a.channel === b.channel && a.to === b.to && a.actionOp === b.actionOp
      && a.groupId === b.groupId,
  });

  const submit = (command: ReturnType<typeof trackedAnimated>) => {
    if (!nodeRef) return;
    emitMotion(nodeRef, { ...command, from: command.from ?? lastVal ?? 0 });
    lastVal = command.to;
  };

  onSettled(() => submit(trackedAnimated()));
  createEffect(trackedAnimated, submit, { defer: true });

  // The active track overrides this base value. A cached panel can remount
  // after the track has retired, without replaying edits made while detached.
  const opacity = () => trackedAnimated().channel === "opacity" ? trackedAnimated().to : undefined;
  return (
    <panel
      id={props.id}
      opacity={opacity()}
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
            trackId: props.id ? `${props.id}-enter-opacity` : undefined,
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

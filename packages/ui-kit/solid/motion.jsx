import { createContext, createEffect, onCleanup, Show, useContext } from "solid-js";
import { motion } from "../tokens.js";
import {
  emitMotion,
  evictMotionElement,
  registerMotionGroup,
  registerSharedElement,
} from "../../../shared/scene.js";

const MotionGroupContext = createContext(null);

export function MotionGroup(props) {
  const groupId = props.groupId || props.id || "motion-group";
  queueMicrotask(() => {
    registerMotionGroup({
      groupId,
      kind: props.mode === "sequence"
        ? { kind: "sequence" }
        : props.staggerMs
          ? { kind: "stagger", delay_ms: Number(props.staggerMs) }
          : { kind: "parallel" },
      trackIds: props.trackIds || [],
    });
  });

  return (
    <MotionGroupContext.Provider value={groupId}>
      <panel
        id={props.id}
        motionGroup={groupId}
        width={props.width}
        height={props.height}
        padding={props.padding}
        gap={props.gap}
        direction={props.direction}
      >
        {props.children}
      </panel>
    </MotionGroupContext.Provider>
  );
}

export function SharedElement(props) {
  let nodeRef = null;
  const groupId = useContext(MotionGroupContext);
  const elId = () => props.id || `shared-${props.sharedId || "item"}`;

  onCleanup(() => {
    if (nodeRef) {
      evictMotionElement(nodeRef, elId(), "SharedElement unmounted");
    }
  });

  return (
    <panel
      id={elId()}
      sharedId={props.sharedId}
      motionGroup={groupId}
      ref={(el) => {
        nodeRef = el;
        queueMicrotask(() => {
          registerSharedElement(el, {
            sharedId: props.sharedId,
            elementId: elId(),
            proxyKind: props.proxyKind || "live_proxy",
            spring: props.spring || motion.spring.smooth,
          });
        });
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

export function Animated(props) {
  let nodeRef = null;
  let lastVal = props.from ?? 0;
  const groupId = useContext(MotionGroupContext);

  const emitForNode = (el, fromVal) => {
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
      groupId: props.groupId ?? groupId,
      actionOp: props.action,
    });
    lastVal = target;
  };

  createEffect(() => {
    const _prop = props.channel || props.prop || "opacity";
    const _target = props.value ?? props.to ?? 1;
    const _action = props.action;
    if (nodeRef) {
      emitForNode(nodeRef, props.from ?? lastVal);
    }
  });

  return (
    <panel
      id={props.id}
      motionGroup={groupId}
      ref={(el) => {
        nodeRef = el;
        queueMicrotask(() => emitForNode(el, props.from ?? 0));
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

export function Transition(props) {
  const groupId = useContext(MotionGroupContext);
  const show = () => props.show !== false;
  const enterMs = () => Number(props.enterDuration ?? motion.duration.compact);
  return (
    <Show when={show()}>
      <panel
        id={props.id}
        motionGroup={groupId}
        padding={props.padding}
        gap={props.gap}
        ref={(el) => {
          queueMicrotask(() => {
            emitMotion(el, {
              trackId: `${props.id || "transition"}-enter-opacity`,
              elementId: props.id,
              channel: "opacity",
              from: 0,
              to: 1,
              durationMs: enterMs(),
              easing: props.easing || "ease_out",
              spring: props.spring,
              groupId: props.groupId ?? groupId,
            });
          });
        }}
      >
        {props.children}
      </panel>
    </Show>
  );
}

export function AnimatedPresence(props) {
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

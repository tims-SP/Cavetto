import { createEffect, Show } from "solid-js";
import { emitAnimation } from "../../../shared/scene.js";

export function Animated(props) {
  let nodeRef = null;
  let lastVal = props.from ?? 0;

  createEffect(() => {
    const prop = props.prop || "opacity";
    const target = Number(props.value ?? props.to ?? 1);
    const dur = Number(props.duration ?? 220);
    const easing = props.easing ?? "spring";
    const action = props.action ?? "start";
    const springOpts = props.spring ?? null;
    if (nodeRef) {
      emitAnimation(
        nodeRef,
        props.trackId || `${props.id || "animated"}-${prop}`,
        prop,
        Number(props.from ?? lastVal),
        target,
        dur,
        easing,
        action,
        springOpts
      );
      lastVal = target;
    }
  });

  return (
    <panel
      id={props.id}
      ref={(el) => {
        nodeRef = el;
        queueMicrotask(() => {
          const prop = props.prop || "opacity";
          const target = Number(props.value ?? props.to ?? 1);
          emitAnimation(
            el,
            props.trackId || `${props.id || "animated"}-${prop}`,
            prop,
            Number(props.from ?? 0),
            target,
            Number(props.duration ?? 220),
            props.easing ?? "spring",
            props.action ?? "start",
            props.spring ?? null
          );
          lastVal = target;
        });
      }}
      width={props.width}
      height={props.height}
      padding={props.padding}
      background={props.background}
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
  const show = () => props.show !== false;
  const enterMs = () => Number(props.enterDuration ?? 180);
  const exitMs = () => Number(props.exitDuration ?? props.exitDurationMs ?? 160);
  const offsetY = () => Number(props.offsetY ?? 8);
  return (
    <Show when={show()}>
      <panel
        id={props.id}
        exitDurationMs={exitMs()}
        exitOffsetY={offsetY()}
        padding={props.padding}
        gap={props.gap}
        ref={(el) => {
          queueMicrotask(() => {
            emitAnimation(el, `${props.id || "transition"}-enter-opacity`, "opacity", 0, 1, enterMs(), props.easing || "ease-out", "start");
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
      enterDuration={props.enterDuration ?? 180}
      exitDuration={props.exitDuration ?? 180}
      offsetY={props.offsetY ?? 10}
      padding={props.padding}
      gap={props.gap}
    >
      {props.children}
    </Transition>
  );
}

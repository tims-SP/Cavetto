// Spec: docs/specs/motion.md
import { createSignal, Show } from "solid-js";
import { mount } from "../../packages/cavetto-sdk/src/index.ts";
import { Animated, MotionGroup, SharedElement } from "../../packages/ui-kit/solid/motion.tsx";

mount(() => {
  const [visible, setVisible] = createSignal(true);
  const [source, setSource] = createSignal(true);
  const [automatic, setAutomatic] = createSignal(true);
  const [opacity, setOpacity] = createSignal(1);
  const [group, setGroup] = createSignal("first");
  // Reuse the same JSX and owner across separate detach and attach batches.
  const cached = (
    <panel id="cache">
      <MotionGroup id="panel" groupId={group()}>
        <Animated id="track" trackId="fade" channel="opacity" value={opacity()} />
        <SharedElement id="detail" sharedId="photo" autoTransition={automatic()} />
      </MotionGroup>
    </panel>
  );
  return (
    <column>
      <button id="toggle" onClick={() => setVisible(value => !value)}>Toggle</button>
      <button id="rename" onClick={() => setGroup(value => value === "first" ? "second" : "first")}>Rename</button>
      <button id="fade" onClick={() => setOpacity(value => value === 1 ? 0 : value + 0.5)}>Fade</button>
      <button id="auto" onClick={() => setAutomatic(value => !value)}>Automatic</button>
      <button id="dispose" onClick={() => setSource(false)}>Remove source</button>
      <SharedElement id="thumb" sharedId="photo" />
      <Show when={source()}>
        <SharedElement id="source" sharedId="other" />
      </Show>
      <Show when={visible()}>{cached}</Show>
    </column>
  );
});

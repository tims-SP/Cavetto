// Build after npm ci from the repository root.
// node --input-type=module -e 'import {buildApplication} from "./tools/app-build.mjs"; await buildApplication({entry:"tests/ts/motion-preference.tsx",output:"dist/motion-preference.debug.js",artifactId:"motion-preference",framework:"uikit",profile:"debug"})'
// cavetto-dev-host --framework uikit --bundle dist/motion-preference.debug.js
// Start the tween, reduce during playback, then clear. The button expands
// immediately on reduce and animates back on clear. Enter still activates it.
// For system preference checks use only Start and Shrink. Toggle reduced
// motion in the OS during playback and verify the count survives the change.
import { createSignal } from "solid-js";
import { mount } from "../../packages/cavetto-sdk/src/index.ts";
import { emitMotion, findById, getRoot, updateMotionEnvironment } from "../../shared/scene.js";
import { Button } from "../../packages/ui-kit/solid/index.js";

mount(() => {
  const [hits, setHits] = createSignal(0);
  const tween = (from: number, to: number) => {
    emitMotion(findById(getRoot(), "target"), {
      trackId: "preview", elementId: "target", channel: "width",
      from, to, durationMs: 8000, easing: "linear",
    });
  };
  return (
    <column padding={24} gap={12} align="start" width="full" height="full" background="#ffffff" color="#111111">
      <row gap={8}>
        <Button onClick={() => tween(90, 450)}>Start</Button>
        <Button onClick={() => tween(450, 90)}>Shrink</Button>
        <Button onClick={() => updateMotionEnvironment({ reduceMotion: true })}>Reduce</Button>
        <Button onClick={() => {
          updateMotionEnvironment({ reduceMotion: null });
          tween(450, 90);
        }}>Clear</Button>
      </row>
      <button id="target" width={90} height={44} background="#157553" color="#ffffff"
        onClick={() => setHits(count => count + 1)}>Preview</button>
      <label>Activations: {hits()}</label>
    </column>
  );
});

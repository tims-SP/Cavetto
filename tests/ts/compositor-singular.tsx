// FTR-SCN-006 G3. Build from the repository root after npm ci.
// node --input-type=module -e 'import {buildApplication} from "./tools/app-build.mjs"; await buildApplication({entry:"tests/ts/compositor-singular.tsx",output:"dist/compositor-singular.debug.js",artifactId:"compositor-singular",framework:"uikit",profile:"debug"})'
// cavetto-dev-host --framework uikit --bundle dist/compositor-singular.debug.js
// Only the top stage's red half-button should be visible and clickable.
// The second stage must stay empty, including after switching renderers.
import { createSignal } from "solid-js";
import { mount } from "../../packages/cavetto-sdk/src/index.ts";

mount(() => {
  const [control, setControl] = createSignal(0);
  const [invalid, setInvalid] = createSignal(0);
  const stage = (singular: boolean) => (
    <panel width={192} height={72} overflow="hidden" background="#dbe4df">
      <panel width={128} height={64} transform2d={singular
        ? { translateX: 128, skewXDeg: 45, skewYDeg: 45 }
        : { translateX: 128 }}>
        <button width={128} height={64} background="#c43535" label="Test"
          onClick={() => singular ? setInvalid(n => n + 1) : setControl(n => n + 1)} />
      </panel>
    </panel>
  );
  return (
    <column padding={24} gap={12} width="full" height="full" background="#ffffff" color="#181818">
      <label>Translated hits: {control()}</label>
      {stage(false)}
      <label>Singular hits: {invalid()}</label>
      {stage(true)}
    </column>
  );
});

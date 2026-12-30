import assert from "node:assert/strict";
import { test } from "node:test";
import { attach, dispatchHostEvent, makeNode, resetScene, setAttr, setListener } from "../../shared/scene.js";
import { carouselOffset, carouselSnap, readCarouselDrag } from "../../packages/ui-kit/solid/carousel-drag.ts";

function motion(x, vx = 0, y = 0) {
  const sample = readCarouselDrag({
    phase: "end", gesture: "one", delta: [x, y], velocity: [vx, 0], size: [160, 60],
  });
  assert.ok(sample);
  return sample;
}

test("Carousel snaps both directions without advancing across a boundary", () => {
  assert.equal(carouselSnap(motion(-70), true, true), 1);
  assert.equal(carouselSnap(motion(70), true, true), -1);
  assert.equal(carouselSnap(motion(-70, -700), true, false), undefined);
  assert.equal(carouselSnap(motion(70, 700), false, true), undefined);
  assert.equal(carouselOffset(motion(-200), true, true), -160);
  assert.equal(carouselOffset(motion(200), true, true), 160);
  assert.equal(carouselOffset(motion(120, 0, 140), true, true), 0);
});

test("A fast short flick commits and a reverse flick vetoes travel", () => {
  assert.equal(carouselSnap(motion(-30), true, true), undefined);
  assert.equal(carouselSnap(motion(-30, -650), true, true), 1);
  assert.equal(carouselSnap(motion(30, 650), true, true), -1);
  assert.equal(carouselSnap(motion(-70, 650), true, true), undefined);
  assert.equal(carouselSnap(motion(23, 650), true, true), undefined);
});

test("Cancellation and malformed samples have no release policy", () => {
  assert.deepEqual(readCarouselDrag({ phase: "cancel", gesture: "one" }), { phase: "cancel", gesture: "one" });
  const valid = motion(-80);
  for (const patch of [
    { phase: "other" }, { gesture: "" }, { size: [0, 60] }, { delta: [NaN, 0] }, { velocity: [Infinity, 0] },
  ]) {
    assert.equal(readCarouselDrag({ ...valid, ...patch }), undefined);
  }
});

test("The same Scene route preserves ordinary clicks and delivers raw drag to another consumer", () => {
  const root = resetScene();
  const button = makeNode("element", "button");
  const panel = makeNode("element", "panel");
  setAttr(panel, "data-drag-axis", "horizontal");
  let clicks = 0;
  const samples = [];
  setListener(button, "click", () => ++clicks);
  setListener(panel, "drag", event => samples.push(event.value.delta[0]));
  attach(root, button);
  attach(root, panel);
  for (const value of [motion(-70), motion(70)]) {
    assert.equal(dispatchHostEvent({ targetNodeId: button.id, eventType: "drag", value }), false);
    assert.equal(dispatchHostEvent({ targetNodeId: panel.id, eventType: "drag", value }), true);
  }
  assert.equal(dispatchHostEvent({ targetNodeId: button.id, eventType: "click" }), true);
  assert.deepEqual(samples, [-70, 70]);
  assert.equal(clicks, 1);
});

/**
 * P4: Vue 3 Custom Host Renderer (`@vue/runtime-core` -> `shared/scene.js`).
 */
import { createRenderer } from "@vue/runtime-core";
import { makeNode, attach, detach, changeText, setAttr, removeAttr, swapListener } from "../shared/scene.js";

const renderer = createRenderer({
  createElement(type) {
    return makeNode("element", type);
  },
  createText(text) {
    return makeNode("text", "", text);
  },
  createComment(text) {
    return makeNode("comment", "", text);
  },
  setText(node, text) {
    changeText(node, text);
  },
  setElementText(el, text) {
    if (el._first && el._first === el._last && el._first.type === "text") {
      if (text === "") detach(el._first);
      else changeText(el._first, text);
      return;
    }
    for (const c of [...el.children]) detach(c);
    if (text !== "") {
      attach(el, makeNode("text", "", text), null);
    }
  },
  patchProp(el, key, prevValue, nextValue) {
    if (/^on[A-Z]/.test(key)) {
      const ev = key.slice(2).toLowerCase();
      swapListener(el, ev, prevValue, nextValue);
    } else if (nextValue === undefined || nextValue === null) {
      removeAttr(el, key);
    } else {
      setAttr(el, key, nextValue);
    }
  },
  insert(child, parent, anchor) {
    attach(parent, child, anchor ?? null);
  },
  remove(child) {
    detach(child);
  },
  parentNode(node) {
    return node.parent ?? null;
  },
  nextSibling(node) {
    return node._next ?? null;
  },
});

export const { createApp, render } = renderer;
export default renderer;

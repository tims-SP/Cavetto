/**
 * P4: Vue 3 Custom Host Renderer (`@vue/runtime-core` -> `shared/scene.js`).
 */
import { createRenderer } from "@vue/runtime-core";
import { makeNode, attach, detach, changeText, setAttr, removeAttr, setListener } from "../shared/scene.js";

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
    for (const c of [...el.children]) detach(c);
    if (text !== "") {
      attach(el, makeNode("text", "", text), null);
    }
  },
  patchProp(el, key, prevValue, nextValue) {
    if (/^on[A-Z]/.test(key)) {
      const ev = key.slice(2).toLowerCase();
      if (typeof prevValue === "function") setListener(el, ev, prevValue, false);
      if (typeof nextValue === "function") setListener(el, ev, nextValue, true);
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
    if (!node.parent) return null;
    const i = node.parent.children.indexOf(node);
    return i >= 0 ? (node.parent.children[i + 1] ?? null) : null;
  },
});

export const { createApp, render } = renderer;
export default renderer;

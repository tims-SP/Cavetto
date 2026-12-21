// Spec: docs/specs/scene-and-host.md (CON-SOLID-RENDERER, CTR-HOST-CONTRACT-0.1, CTR-SPIDERMONKEY-RUNTIME)
import {createRenderer} from "@solidjs/universal";
import {For, Match, Repeat, Show} from "solid-js";
import {makeNode,attach,detach,changeText,setAttr,removeAttr,swapListener,getRoot} from "../shared/scene.js";
import type { SceneNode } from "../shared/scene.js";

interface DevInstance {
  instance_id: string;
  component_name: string;
  parent_instance_id: string | null;
  node_ids: number[];
  generated_line: number | null;
  generated_column: number | null;
}

interface DevOwnership {
  instances: Record<string, DevInstance>;
  nodeToInstance: Record<number, string>;
}

declare global {
  var __cavettoDevOwnership: DevOwnership | undefined;
  var __cavettoReadDevOwnership: (() => string) | undefined;
}
function applyProperty(n: SceneNode, k: string, v: unknown, previous: unknown) {
  if (k === "selectable" && v != null) {
    // Reject before replacing an already valid value or mutating the Scene.
    if (typeof v !== "boolean") throw new TypeError("selectable must be a boolean");
    if (n.type !== "element" || !/^(label|text|span|p|paragraph)$/i.test(n.name)) {
      throw new TypeError("selectable requires a plain text element");
    }
  }
  if(/^on[A-Z]/.test(k)){
    const event=k.slice(2).toLowerCase();
    swapListener(n,event,previous,v);
  }else if(v===undefined||v===null)removeAttr(n,k);else setAttr(n,k,v);
}
// Keep build conditions inline. esbuild replaces these at compile time and
// removes all dev instrumentation from both packaged and workspace releases.
// SpiderMonkey never reads a global process object.
let _devInstSeq = 0;
interface DevOwner {
  instance: Omit<DevInstance, "node_ids">;
  parent: DevOwner | null;
}

const _devCompStack: DevOwner[] = [];
const _devNodeOwners = process.env.NODE_ENV !== "production" ? new WeakMap<SceneNode, DevOwner>() : undefined;

function rememberOwner(node: SceneNode) {
  const owner = _devCompStack[_devCompStack.length - 1];
  if (owner) _devNodeOwners?.set(node, owner);
}

// Keep the producer with the JSX object for as long as Solid retains it.
// Project only the active root when an inspector asks. A cached panel keeps
// its original source after remount, while disposed branches need no registry.
function mountedOwnership(): DevOwnership {
  const state: DevOwnership = { instances: {}, nodeToInstance: {} };
  const root = getRoot();
  if (!root || !_devNodeOwners) return state;
  const pending = [root];
  while (pending.length) {
    const node = pending.pop()!;
    for (let child = node._last; child; child = child._prev) pending.push(child);
    const owner = _devNodeOwners.get(node);
    if (!owner) continue;
    for (let current: DevOwner | null = owner; current; current = current.parent) {
      const instance = current.instance;
      if (state.instances[instance.instance_id]) break;
      state.instances[instance.instance_id] = { ...instance, node_ids: [] };
    }
    const id = owner.instance.instance_id;
    state.nodeToInstance[node.id] = id;
    state.instances[id]!.node_ids.push(node.id);
  }
  return state;
}

if (process.env.NODE_ENV !== "production") {
  Object.defineProperty(globalThis, "__cavettoDevOwnership", { configurable: true, get: mountedOwnership });
  globalThis.__cavettoReadDevOwnership = () => JSON.stringify(Object.values(mountedOwnership().instances));
}

function _parseTopStackLoc(stackStr: unknown): { line: number; column: number } | null {
  if (typeof stackStr !== "string") return null;
  const lines = stackStr.split("\n");
  // new Error() is created inside createComponentDev. In bundled code both
  // this helper and its caller share one URL. Skip the first location in both
  // V8 ("at …") and SpiderMonkey ("…@…") stack formats.
  let inRenderer = true;
  for (const line of lines) {
    const m = line.match(/:(\d+):(\d+)\)?\s*$/);
    if (!m) continue;
    if (inRenderer) {
      inRenderer = false;
      continue;
    }
    return { line: Number(m[1]), column: Math.max(0, Number(m[2]) - 1) };
  }
  return null;
}

const _renderer=createRenderer({
  createElement(name: string, staticProps?: Record<string, unknown>) {
    const node=makeNode("element",name);
    if (process.env.NODE_ENV !== "production") {
      // Only transformed JSX with an exact source position carries the third
      // argument. Never guess a source for direct renderer calls or text nodes.
      if (!_devCompStack.length && arguments[2] === true) {
        const loc = _parseTopStackLoc(new Error().stack);
        if (loc) _devNodeOwners?.set(node, { parent: null, instance: {
          instance_id: "comp-" + ++_devInstSeq, component_name: name, parent_instance_id: null,
          generated_line: loc.line, generated_column: loc.column,
        } });
      } else rememberOwner(node);
    }
    if(staticProps){
      for(const k in staticProps){
        applyProperty(node,k,staticProps[k],undefined);
      }
    }
    return node;
  },
  createTextNode(t: unknown) {
    const node = makeNode("text","",t);
    if (process.env.NODE_ENV !== "production") rememberOwner(node);
    return node;
  },
  replaceText(n: SceneNode, t: unknown) { changeText(n, t); },
  setProperty(n: SceneNode, k: string, v: unknown, previous: unknown) { applyProperty(n, k, v, previous); },
  insertNode(parent: SceneNode, node: SceneNode, anchor?: SceneNode | null) { attach(parent, node, anchor); },
  removeNode(parent: SceneNode, node: SceneNode) {
    if (node.parent !== parent) throw Error("Remove parent mismatch");
    detach(node);
  },
  isTextNode(n: SceneNode) { return n.type === "text"; },
  getParentNode(n: SceneNode) { return n.parent ?? undefined; },
  getFirstChild(n: SceneNode) { return n._first ?? undefined; },
  getNextSibling(n: SceneNode) { return n._next ?? undefined; }
});
// Solid can read a control-flow child long after the component that
// supplied it has returned (e.g. opening a Select). Capture only the public
// child getter and render callback. No owner internals or extra effects.
function readChild<T>(owner: DevOwner, read: () => T): T {
  if (_devCompStack.length) return read();
  _devCompStack.push(owner);
  try { return read(); } finally { _devCompStack.pop(); }
}

function scopedChildren(component: unknown, props: unknown, owner: DevOwner) {
  if ((component !== Show && component !== For && component !== Match && component !== Repeat)
      || !props || typeof props !== "object") return props;
  const child = Object.getOwnPropertyDescriptor(props, "children");
  // A Proxy must return the exact value of a frozen data property.
  if (child && !child.configurable && "value" in child && !child.writable) return props;
  let previous: unknown;
  let bound: unknown;
  return new Proxy(props, {
    get(target, key, receiver) {
      if (key !== "children") return Reflect.get(target, key, receiver);
      const value = readChild(owner, () => Reflect.get(target, key, receiver));
      if (typeof value !== "function") return value;
      if (previous !== value) {
        previous = value;
        // Preserve arity (Show distinguishes render callbacks from accessors)
        // and stable identity while the same callback is supplied.
        bound = new Proxy(value, {
          apply(fn, self, args) {
            return readChild(owner, () => Reflect.apply(fn, self, args));
          }
        });
      }
      return bound;
    }
  });
}

const _origCreateComponent = _renderer.createComponent;
export const createComponent = process.env.NODE_ENV !== "production"
  ? function createComponentDev(Comp: { name?: string; displayName?: string }, props: unknown) {
      const parent = _devCompStack[_devCompStack.length - 1] ?? null;
      const instance_id = `comp-${++_devInstSeq}`;
      const loc = _parseTopStackLoc(new Error().stack || "");
      const entry = {
        instance_id,
        component_name: (Comp && (Comp.name || Comp.displayName)) || "Anonymous",
        parent_instance_id: parent?.instance.instance_id ?? null,
        generated_line: loc ? loc.line : null,
        generated_column: loc ? loc.column : null,
      };
      const owner = { instance: entry, parent };
      _devCompStack.push(owner);
      try {
        return _origCreateComponent(Comp as never, scopedChildren(Comp, props, owner) as never);
      } finally {
        _devCompStack.pop();
      }
    }
  : _origCreateComponent;
const {render:_renderRaw,effect,memo,createElement,createTextNode,
  insertNode,spread,setProp,mergeProps,applyRef,ref}=_renderer;
// 本渲染器的 JSX 运行时只会生成 SceneNode；solid-js 的 Element 类型更宽（含基础值与 undefined），
// 在 renderer 边界收窄为 SceneNode 以便调用方通过 JSX.Element 保持渲染器中立类型。
export function render(code: () => import("solid-js").Element, root: SceneNode): () => void {
  return _renderRaw(code as () => SceneNode, root);
}
export {effect,memo,createElement,createTextNode,
  insertNode,spread,setProp,mergeProps,applyRef,ref};
const INNER_OWNED={};
export function insert(parent: SceneNode, accessor: unknown, marker?: unknown, initial?: unknown, options?: unknown): unknown {
  const read = accessor as (() => unknown) | undefined;
  if(marker===undefined&&typeof accessor==="function"&&initial===undefined&&!options){
    let textNode: SceneNode | null = null;
    let prevValue: unknown = undefined;
    let isText = false;
    return effect(() => {
      const v = read ? read() : undefined;
      const t=typeof v;
      if((t==="string"&&v!=="")||t==="number"){
        return t==="string"?v:""+v;
      }
      if((v===null||v===undefined)||t==="boolean"||v===""){
        return null;
      }
      if(t==="function"){
        if(textNode!==null&&textNode.parent===parent){
          detach(textNode);
        }
        textNode=null;
        isText=false;
        prevValue=undefined;
        _renderer.insert(parent, v as never, undefined, undefined, undefined);
        return INNER_OWNED;
      }
      return v;
    },(value)=>{
      if(value===INNER_OWNED)return;
      if(value===null){
        if(textNode!==null&&textNode.parent===parent){
          detach(textNode);
        }else if(!isText&&prevValue!==undefined){
          _renderer.insert(parent, null, undefined, prevValue as never, undefined);
        }
        textNode=null;
        isText=false;
        prevValue=null;
        return;
      }
      const tv=typeof value;
      if(tv==="string"){
        if(isText&&value===prevValue&&textNode!==null&&textNode.parent===parent)return;
        if(isText&&textNode!==null&&textNode.parent===parent){
          changeText(textNode,value);
        }else{
          if(!isText&&prevValue!==undefined){
            while(parent._first!==null)detach(parent._first);
          }
          textNode=makeNode("text","",value);
          attach(parent,textNode);
        }
        isText=true;
        prevValue=value;
        return;
      }
      if(isText&&textNode!==null&&textNode.parent===parent){
        detach(textNode);
        textNode=null;
        prevValue=undefined;
      }
      isText=false;
      _renderer.insert(parent, value as never, undefined, prevValue as never, undefined);
      prevValue=value;
    });
  }
  if(marker!==undefined&&typeof accessor==="function"&&initial===undefined){
    let textNode: SceneNode | null = null;
    return _renderer.insert(parent, () => {
      const v = read ? read() : undefined;
      if(typeof v==="string"||typeof v==="number"){
        const s=""+v;
        if(textNode&&textNode.parent===parent){
          changeText(textNode,s);
          return textNode;
        }
        textNode=makeNode("text","",s);
        return textNode;
      }
      textNode=null;
      return v;
    }, marker as never, initial as never, options as never);
  }
  return _renderer.insert(parent, accessor as never, marker as never, initial as never, options as never);
}
export {For,Repeat,Show,Switch,Match,flush,onSettled} from "solid-js";

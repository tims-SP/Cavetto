import {createRenderer} from "@solidjs/universal";
import {makeNode,attach,detach,changeText,setAttr,removeAttr,swapListener} from "../shared/scene.js";
function applyProperty(n,k,v,previous){
  if(/^on[A-Z]/.test(k)){
    const event=k.slice(2).toLowerCase();
    swapListener(n,event,previous,v);
  }else if(v===undefined||v===null)removeAttr(n,k);else setAttr(n,k,v);
}
const _isDevBuild = typeof process === "undefined" ? true : process.env.NODE_ENV !== "production";
let _devInstSeq = 0;
const _devCompStack = [];
function _devOwnershipRoot() {
  if (!globalThis.__cavettoDevOwnership) {
    globalThis.__cavettoDevOwnership = { instances: {}, nodeToInstance: {} };
    globalThis.__cavettoReadDevOwnership = () =>
      JSON.stringify(Object.values(globalThis.__cavettoDevOwnership.instances));
  }
  return globalThis.__cavettoDevOwnership;
}
function _parseTopStackLoc(stackStr) {
  if (typeof stackStr !== "string") return null;
  const lines = stackStr.split("\n");
  for (const line of lines) {
    const m = line.match(/:(\d+):(\d+)\)?\s*$/);
    if (m && !line.includes("renderers/solid.js") && !line.includes("_parseTopStackLoc")) {
      return { line: Number(m[1]), column: Math.max(0, Number(m[2]) - 1) };
    }
  }
  return null;
}

const _renderer=createRenderer({
  createElement(name,staticProps){
    const node=makeNode("element",name);
    if(_isDevBuild && _devCompStack.length > 0){
      const cur = _devCompStack[_devCompStack.length - 1];
      cur.node_ids.push(node.id);
      _devOwnershipRoot().nodeToInstance[node.id] = cur.instance_id;
    }
    if(staticProps){
      for(const k in staticProps){
        applyProperty(node,k,staticProps[k],undefined);
      }
    }
    return node;
  },
  createTextNode(t){
    const node = makeNode("text","",t);
    if(_isDevBuild && _devCompStack.length > 0){
      const cur = _devCompStack[_devCompStack.length - 1];
      cur.node_ids.push(node.id);
      _devOwnershipRoot().nodeToInstance[node.id] = cur.instance_id;
    }
    return node;
  },
  replaceText(n,t){changeText(n,t);},
  setProperty(n,k,v,previous){applyProperty(n,k,v,previous);},
  insertNode(parent,node,anchor){attach(parent,node,anchor);},
  removeNode(parent,node){
    if(node.parent!==parent)throw Error("Remove parent mismatch");
    if(_isDevBuild && globalThis.__cavettoDevOwnership){
      const own = globalThis.__cavettoDevOwnership;
      const iid = own.nodeToInstance[node.id];
      if(iid && own.instances[iid]){
        own.instances[iid].node_ids = own.instances[iid].node_ids.filter((id)=>id!==node.id);
      }
      delete own.nodeToInstance[node.id];
    }
    detach(node);
  },
  isTextNode(n){return n.type==="text";},
  getParentNode(n){return n.parent??null;},
  getFirstChild(n){return n._first??null;},
  getNextSibling(n){return n._next??null;}
});
const _origCreateComponent = _renderer.createComponent;
export const createComponent = _isDevBuild
  ? function createComponentDev(Comp, props) {
      const parent = _devCompStack.length > 0 ? _devCompStack[_devCompStack.length - 1].instance_id : null;
      const instance_id = `comp-${++_devInstSeq}`;
      const loc = _parseTopStackLoc(new Error().stack || "");
      const entry = {
        instance_id,
        component_name: (Comp && (Comp.name || Comp.displayName)) || "Anonymous",
        parent_instance_id: parent,
        node_ids: [],
        generated_line: loc ? loc.line : null,
        generated_column: loc ? loc.column : null,
      };
      _devOwnershipRoot().instances[instance_id] = entry;
      _devCompStack.push(entry);
      try {
        return _origCreateComponent(Comp, props);
      } finally {
        _devCompStack.pop();
      }
    }
  : _origCreateComponent;
export const {render,effect,memo,createElement,createTextNode,
  insertNode,spread,setProp,mergeProps,applyRef,ref}=_renderer;
const INNER_OWNED={};
export function insert(parent,accessor,marker,initial,options){
  if(marker===undefined&&typeof accessor==="function"&&initial===undefined&&!options){
    let textNode=null;
    let prevValue=undefined;
    let isText=false;
    return effect(()=>{
      const v=accessor();
      const t=typeof v;
      if((t==="string"&&v!=="")||t==="number"){
        return t==="string"?v:""+v;
      }
      if(v==null||t==="boolean"||v===""){
        return null;
      }
      if(t==="function"){
        if(textNode!==null&&textNode.parent===parent){
          detach(textNode);
        }
        textNode=null;
        isText=false;
        prevValue=undefined;
        _renderer.insert(parent,v,undefined,undefined,undefined);
        return INNER_OWNED;
      }
      return v;
    },(value)=>{
      if(value===INNER_OWNED)return;
      if(value===null){
        if(textNode!==null&&textNode.parent===parent){
          detach(textNode);
        }else if(!isText&&prevValue!==undefined){
          _renderer.insert(parent,null,undefined,prevValue,undefined);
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
      _renderer.insert(parent,value,undefined,prevValue,undefined);
      prevValue=value;
    });
  }
  if(marker!==undefined&&typeof accessor==="function"&&initial===undefined){
    let textNode=null;
    return _renderer.insert(parent,()=>{
      const v=accessor();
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
    },marker,initial,options);
  }
  return _renderer.insert(parent,accessor,marker,initial,options);
}
export {For,Repeat,Show,Switch,Match,flush,onSettled} from "solid-js";

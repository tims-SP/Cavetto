import {createRenderer} from "@solidjs/universal";
import {makeNode,attach,detach,changeText,setAttr,removeAttr,swapListener} from "../shared/scene.js";
function applyProperty(n,k,v,previous){
  if(/^on[A-Z]/.test(k)){
    const event=k.slice(2).toLowerCase();
    swapListener(n,event,previous,v);
  }else if(v===undefined||v===null)removeAttr(n,k);else setAttr(n,k,v);
}
const _renderer=createRenderer({
  createElement(name,staticProps){
    const node=makeNode("element",name);
    if(staticProps){
      for(const k in staticProps){
        applyProperty(node,k,staticProps[k],undefined);
      }
    }
    return node;
  },
  createTextNode(t){return makeNode("text","",t);},
  replaceText(n,t){changeText(n,t);},
  setProperty(n,k,v,previous){applyProperty(n,k,v,previous);},
  insertNode(parent,node,anchor){attach(parent,node,anchor);},
  removeNode(parent,node){if(node.parent!==parent)throw Error("Remove parent mismatch");detach(node);},
  isTextNode(n){return n.type==="text";},
  getParentNode(n){return n.parent;},
  getFirstChild(n){return n._first??null;},
  getNextSibling(n){return n._next??null;}
});
export const {render,effect,memo,createComponent,createElement,createTextNode,
  insertNode,spread,setProp,mergeProps,applyRef,ref}=_renderer;
export function insert(parent,accessor,marker,initial,options){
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
export {For,Repeat,Show,Switch,Match,flush} from "solid-js";

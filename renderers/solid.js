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
  getParentNode(n){return n.parent??null;},
  getFirstChild(n){return n._first??null;},
  getNextSibling(n){return n._next??null;}
});
export const {render,effect,memo,createComponent,createElement,createTextNode,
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

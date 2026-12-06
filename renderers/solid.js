import {createRenderer} from "solid-js/universal";
import {makeNode,attach,detach,changeText,setAttr,removeAttr,setListener,swapListener} from "../shared/scene.js";
export const {render,effect,memo,createComponent,createElement,createTextNode,
  insertNode,insert,spread,setProp,mergeProps,use}=createRenderer({
  createElement(name){return makeNode("element",name);},
  createTextNode(t){return makeNode("text","",t);},
  replaceText(n,t){changeText(n,t);},
  setProperty(n,k,v,previous){
    if(/^on[A-Z]/.test(k)){
      const event=k.slice(2).toLowerCase();
      swapListener(n,event,previous,v);
    }else if(v===undefined||v===null)removeAttr(n,k);else setAttr(n,k,v);
  },
  insertNode(parent,node,anchor){attach(parent,node,anchor);},
  removeNode(parent,node){if(node.parent!==parent)throw Error("Remove parent mismatch");detach(node);},
  isTextNode(n){return n.type==="text";},
  getParentNode(n){return n.parent;},
  getFirstChild(n){return n._first??null;},
  getNextSibling(n){return n._next??null;}
});
export {For,Show,Index} from "solid-js";

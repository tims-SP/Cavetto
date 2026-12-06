import {createRenderer} from "svelte/renderer";
import {makeNode,attach,detach,changeText,setAttr,removeAttr,setListener} from "../shared/scene.js";
export default createRenderer({
  createFragment(){return makeNode("fragment");},
  createElement(name){return makeNode("element",name);},
  createText(data){return makeNode("text","",data);},
  createComment(data){return makeNode("comment","",data);},
  getNodeType(n){return n.type;},
  getText(n){return n.data;},
  setText(n,t){changeText(n,t);},
  getAttribute(n,k){return n.attrs[k]??null;},
  setAttribute(n,k,v){setAttr(n,k,v);},
  removeAttribute(n,k){removeAttr(n,k);},
  hasAttribute(n,k){return Object.prototype.hasOwnProperty.call(n.attrs,k);},
  getFirstChild(n){return n._first??null;},
  getLastChild(n){return n._last??null;},
  getNextSibling(n){return n._next??null;},
  getParent(n){return n.parent;},
  insert(parent,node,anchor){attach(parent,node,anchor);},
  remove(n){detach(n);},
  addEventListener(n,k,handler){setListener(n,k,handler,true);},
  removeEventListener(n,k,handler){setListener(n,k,handler,false);}
});

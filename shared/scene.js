// Shared non-DOM scene graph. Each framework uses the same host protocol.
// The mutations can be emitted to JSI without serializing JS callback closures.
let nextId=1, listenerSeq=1, generation=1, ops=[], root=null;
const nodeMap=new Map();
const scalar=v=>typeof v==="function"?"[function]":v===undefined?null:v;
function record(op){ops.push(op);}
export function currentGeneration(){return generation;}
export function nextGeneration(){generation+=1;return generation;}
function makeChildrenGetter(){
  return function(){
    if(!this._dirty&&this._children)return this._children;
    const arr=[];
    for(let c=this._first;c;c=c._next)arr.push(c);
    this._children=arr;
    this._dirty=false;
    return arr;
  };
}
const getChildren=makeChildrenGetter();
function deepEqual(a,b){
  if(a===b)return true;
  if(typeof a==="function"&&typeof b==="function")return true;
  if(!a||!b||typeof a!=="object"||typeof b!=="object")return false;
  if(Array.isArray(a)){
    if(!Array.isArray(b)||a.length!==b.length)return false;
    for(let i=0;i<a.length;i++)if(!deepEqual(a[i],b[i]))return false;
    return true;
  }
  if(Array.isArray(b))return false;
  const ka=Object.keys(a),kb=Object.keys(b);
  if(ka.length!==kb.length)return false;
  for(let i=0;i<ka.length;i++){
    const k=ka[i];
    if(!Object.prototype.hasOwnProperty.call(b,k)||!deepEqual(a[k],b[k]))return false;
  }
  return true;
}
export function makeNode(type,name="",data=""){
  const isVirtual=type==="fragment"&&root!==null;
  const n={id:isVirtual?0:nextId++,type,name,data:String(data),attrs:{},parent:null,listeners:{},_first:null,_last:null,_prev:null,_next:null,_children:[],_dirty:false,_virtual:isVirtual};
  Object.defineProperty(n,"children",{get:getChildren,enumerable:true,configurable:true});
  if(!isVirtual){
    nodeMap.set(n.id,n);
    record(["create",n.id,type,name,String(data)]);
  }
  return n;
}
export function resetScene(){nextId=1;ops=[];nodeMap.clear();root=null;root=makeNode("fragment");return root;}
export function getRoot(){return root;}
export function findByNumericId(id){return nodeMap.get(id)??null;}
function encodeUtf8Bytes(str){
  if(typeof TextEncoder==="function")return new TextEncoder().encode(str).buffer;
  const out=[];
  for(let i=0;i<str.length;i++){
    const c=str.charCodeAt(i);
    if(c<0x80)out.push(c);
    else if(c<0x800)out.push(0xc0|(c>>6),0x80|(c&0x3f));
    else out.push(0xe0|(c>>12),0x80|((c>>6)&0x3f),0x80|(c&0x3f));
  }
  return new Uint8Array(out).buffer;
}
export function flush(){
  const batch=ops;ops=[];
  if(batch.length && globalThis.__CAVETTO_USE_BINARY__ && typeof globalThis.cavettoEmitBinary==="function"){
    globalThis.cavettoEmitBinary(encodeUtf8Bytes(JSON.stringify(batch)));
  }else if(typeof globalThis.cavettoEmit==="function"){
    globalThis.cavettoEmit(JSON.stringify(batch));
  }
  return batch;
}
export function emitAnimation(node,trackId,prop,fromValue,toValue,durationMs=180,easing="ease-out",actionOp="start",springOpts=null){
  const nid=typeof node==="number"?node:node?.id;
  if(!nid)return;
  const cmd={track_id:String(trackId),action:{op:actionOp},property:String(prop),from:Number(fromValue),to:Number(toValue),duration_ms:Math.max(0,Math.round(durationMs)),easing:easing??null};
  if(springOpts&&typeof springOpts==="object"){
    if(springOpts.stiffness!=null)cmd.stiffness=Number(springOpts.stiffness);
    if(springOpts.damping!=null)cmd.damping=Number(springOpts.damping);
    if(springOpts.mass!=null)cmd.mass=Number(springOpts.mass);
  }
  record(["anim",nid,cmd]);
}
export function attach(parent,node,before=null){
  if(node.type==="fragment"){for(const child of [...node.children])attach(parent,child,before);return;}
  // Solid's keyed reconciliation may insert an existing node before itself.
  if(node===before && node.parent===parent)return;
  if(before!==null && before.parent!==parent)throw Error("Anchor not in target parent");
  if(node===parent)throw Error("Self-parenting");
  for(let p=parent;p;p=p.parent)if(p===node)throw Error("Cycle");
  if(node.parent)detach(node);
  node.parent=parent;
  if(before===null){
    const last=parent._last;
    node._prev=last;
    node._next=null;
    if(last)last._next=node;else parent._first=node;
    parent._last=node;
  }else{
    const prev=before._prev;
    node._prev=prev;
    node._next=before;
    if(prev)prev._next=node;else parent._first=node;
    before._prev=node;
  }
  parent._dirty=true;
  if(!parent._virtual)record(["insert",parent.id,node.id,before?.id??null]);
}
export function detach(node){
  if(!node.parent)return;
  const p=node.parent;
  const prev=node._prev,next=node._next;
  if(prev)prev._next=next;else p._first=next;
  if(next)next._prev=prev;else p._last=prev;
  node._prev=null;node._next=null;node.parent=null;
  p._dirty=true;
  if(!p._virtual)record(["remove",p.id,node.id]);
}
export function changeText(node,value){const text=String(value);if(text!==node.data){node.data=text;record(["text",node.id,text]);}}
export function setAttr(node,key,value){
  if(Object.prototype.hasOwnProperty.call(node.attrs,key)&&deepEqual(node.attrs[key],value))return;
  node.attrs[key]=value;record(["attr",node.id,key,scalar(value)]);
}
export function removeAttr(node,key){
  if(!Object.prototype.hasOwnProperty.call(node.attrs,key))return;
  delete node.attrs[key];record(["attr",node.id,key,null]);
}
export function setListener(node,type,handler,enabled=true){
  if(!node.listeners[type])node.listeners[type]=new Set();
  const wasEnabled=node.listeners[type].size>0;
  if(enabled){
    handler.__cavettoMeta={listenerId:listenerSeq++,generation};
    node.listeners[type].add(handler);
  }else{
    node.listeners[type].delete(handler);
  }
  const nowEnabled=node.listeners[type].size>0;
  if(nowEnabled!==wasEnabled)record(["event",node.id,type,nowEnabled]);
}
export function swapListener(node,type,prevHandler,nextHandler){
  if(typeof prevHandler==="function"&&typeof nextHandler==="function"){
    const set=node.listeners[type];
    if(set&&set.has(prevHandler)){
      set.delete(prevHandler);
      nextHandler.__cavettoMeta={listenerId:listenerSeq++,generation};
      set.add(nextHandler);
      return;
    }
  }
  if(typeof prevHandler==="function")setListener(node,type,prevHandler,false);
  if(typeof nextHandler==="function")setListener(node,type,nextHandler,true);
}
export function findById(node,id){
  if(!node)return null;
  if(node.attrs?.id===id)return node;
  for(const child of node.children){const x=findById(child,id);if(x)return x;}return null;
}
export function dispatchHostEvent(payload){
  const list=Array.isArray(payload)?payload:[payload];
  let stopped=false;
  for(const ev of list){
    if(stopped||!ev)break;
    const evType=ev.eventType??ev.event_type??ev.type??"click";
    if(evType==="__cavetto_matched_init"&&typeof globalThis.__cavettoMatchedInit==="function"){
      globalThis.__cavettoMatchedInit();
      continue;
    }
    if(evType==="__cavetto_matched_step"&&typeof globalThis.__cavettoMatchedStep==="function"){
      globalThis.__cavettoMatchedStep(ev.sequence??ev.value??1);
      continue;
    }
    if(evType==="__cavetto_bench_step"&&typeof globalThis.__cavettoBenchStep==="function"){
      globalThis.__cavettoBenchStep(ev.text??"",ev.sequence??0);
      continue;
    }
    const node=findByNumericId(ev.targetNodeId??ev.target_node_id)??(ev.publicId?findById(root,ev.publicId):null);
    if(!node)continue;
    const handlers=node.listeners[evType];
    if(!handlers||handlers.size===0)continue;
    const eventObj={
      ...ev,
      type:evType,
      target:node,
      currentTarget:node,
      stopPropagation(){stopped=true;},
    };
    for(const cb of [...handlers])cb(eventObj);
  }
  return true;
}
globalThis.__cavettoDispatchEvent=dispatchHostEvent;
export function dispatchEvent(id,type="click"){
  const node=findById(root,id);
  if(!node)throw Error("Event target not found: "+id);
  const handlers=node.listeners[type];
  if(!handlers||handlers.size===0)throw Error("No event listener for "+type);
  for(const callback of [...handlers])callback({type,target:node});
}
export function getText(node){return node.type==="text"?node.data:node.children.map(getText).join("");}
export function snapshot(node=root){
  if(!node)throw Error("No root");
  const result={type:node.type};
  if(node.type==="element"){result.name=node.name;result.attrs=Object.fromEntries(Object.entries(node.attrs).filter(([key])=>!/^on/i.test(key)));}
  if(node.type==="text")result.text=node.data;
  if(node.children.length)result.children=node.children.map(snapshot);
  return result;
}
export function assertScene(count,start,theme){
  const panel=findById(root,"app"),counter=findById(root,"counter"),list=findById(root,"tracks");
  if(!panel||!counter||!list)throw Error("Required nodes missing");
  if(getText(counter).trim()!=="Count: "+count)throw Error("Counter mismatch: "+getText(counter));
  if(panel.attrs.theme!==theme)throw Error("Theme mismatch: "+panel.attrs.theme);
  const rows=list.children.filter(x=>x.type==="element"&&x.name==="row");
  if(rows.length!==48)throw Error("Rendered rows: "+rows.length);
  if(rows[0].attrs.id!=="track-"+start)throw Error("First row mismatch: "+rows[0].attrs.id);
  if(rows[47].attrs.id!=="track-"+(start+47))throw Error("Last row mismatch");
  return {count,start,theme,renderedRows:rows.length};
}
export function assertEventClicks(count){
  const eventButton=findById(root,"event-button");
  if(!eventButton||getText(eventButton).trim()!=="Clicks: "+count)
    throw Error("Event clicks mismatch: "+(eventButton&&getText(eventButton)));
}
export function assertReorder(){
  const list=findById(root,"reorder");
  if(!list)throw Error("Reorder list missing");
  const rows=list.children.filter(x=>x.type==="element"&&x.name==="row");
  if(rows.length!==1000)throw Error("Keyed list size "+rows.length);
  if(rows[0].attrs.id!=="order-0" || rows[999].attrs.id!=="order-999")
    throw Error("Incorrect keyed reorder endpoints");
}

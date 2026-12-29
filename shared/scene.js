// Spec: docs/specs/scene-and-host.md, docs/specs/devtools-and-ci-runbook.md (CON-SCENE-MUTATION, CON-BENCHMARK-MATRIX, CTR-HOST-CONTRACT-0.1, CTR-GCP-0.1)
// Shared non-DOM scene graph. Each framework uses the same host protocol.
// The mutations can be emitted to JSI without serializing JS callback closures.
let nextId=1, generation=1, ops=[], root=null;
const nodeMap=new Map();
let detachedCandidates=[];
let sceneToken={};
const pendingMotion=new Map();
const sharedEndpoints = new Map();
let sharedDeclarations = new WeakMap();
let groupDeclarations = new WeakMap();
let dirtySharedEndpoints = false;
const scalar=v=>typeof v==="function"?"[function]":v===undefined?null:v;
function record(op){
  // A component may register Motion from its ref before its parent has
  // reached the visible root. Never send a command for an unknown host ID.
  if(op[0]==="motion" && op[1]!=null && !nodeMap.has(op[1])){
    let waiting=pendingMotion.get(op[1]);
    if(!waiting)pendingMotion.set(op[1],waiting=[]);
    waiting.push(op);
    return;
  }
  ops.push(op);
}
export function currentGeneration(){return generation;}
function resetMotionDeclarations() {
  groupDeclarations = new WeakMap();
  sharedEndpoints.clear();
  sharedDeclarations = new WeakMap();
  dirtySharedEndpoints = false;
}
export function nextGeneration() {
  resetMotionDeclarations();
  generation += 1;
  return generation;
}
class SceneNode{
  constructor(id,type,name,data,isVirtual){
    this._sceneToken=sceneToken;
    this.id=id;
    this.type=type;
    this.name=name;
    this.data=data;
    this.attrs=type==="element"?{}:null;
    this.parent=null;
    this.listeners=null;
    this._first=null;
    this._last=null;
    this._prev=null;
    this._next=null;
    this._children=null;
    this._virtual=isVirtual;
  }
  // Drop our reference on structural edits without mutating a snapshot
  // already held by a caller. Detached children may own large subtrees.
  get children(){
    if(this._children)return this._children;
    const arr=[];
    for(let c=this._first;c;c=c._next)arr.push(c);
    this._children=arr;
    return arr;
  }
}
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
  const text=typeof data==="string"?data:String(data);
  return new SceneNode(isVirtual?0:nextId++,type,name,text,isVirtual);
}

// Solid may retain JSX across turns while the host frees detached subtrees
// at the end of each batch. Build from the current JS state on every mount,
// preserving identities for moves within one batch. Detached edits stay local.
function published(node){return nodeMap.get(node.id)===node;}
function publishSubtree(node){
  if(published(node))return;
  const stack=[node];
  while(stack.length){
    const current=stack.pop();
    if(!published(current)){
      nodeMap.set(current.id,current);
      record(["create",current.id,current.type,current.name,current.data]);
      if(current.attrs)for(const key of Object.keys(current.attrs)){
        record(["attr",current.id,key,scalar(current.attrs[key])]);
      }
      if(current.listeners)for(const key of Object.keys(current.listeners)){
        if(current.listeners[key].size)record(["event",current.id,key,true]);
      }
      // Solid can retain this node without re-running the ref. A weak
      // declaration follows cached JSX without keeping a discarded node alive.
      const group = groupDeclarations.get(current);
      if (group) record(["motion", current.id, group]);
      const shared = sharedDeclarations.get(current);
      if (shared) publishShared(current.id, shared);
      const waiting=pendingMotion.get(current.id);
      if(waiting){
        for(const command of waiting)record(command);
        pendingMotion.delete(current.id);
      }
      for(let child=current._last;child;child=child._prev)stack.push(child);
    }
    if(current!==node)record(["insert",current.parent.id,current.id,null]);
  }
}
function pruneDetachedSubtree(node){
  const stack=[node];
  while(stack.length){
    const current=stack.pop();
    if(!published(current))continue;
    nodeMap.delete(current.id);
    sharedEndpoints.delete(current.id);
    for(let child=current._first;child;child=child._next)stack.push(child);
  }
}
export function resetScene(){
  nextId=1;ops=[];sceneToken={};nodeMap.clear();pendingMotion.clear();
  resetMotionDeclarations();
  detachedCandidates=[];root=null;root=makeNode("fragment");publishSubtree(root);
  return root;
}
export function getRoot(){return root;}
export function findByNumericId(id){return nodeMap.get(id)??null;}
const textEncoder=typeof TextEncoder==="function"?new TextEncoder():null;
function encodeUtf8Bytes(str){
  if(textEncoder)return textEncoder.encode(str).buffer;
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
  pairSharedEndpoints();
  const batch=ops;ops=[];
  pendingMotion.clear();
  if(batch.length && globalThis.__CAVETTO_USE_BINARY__ && typeof globalThis.cavettoEmitBinary==="function"){
    globalThis.cavettoEmitBinary(encodeUtf8Bytes(JSON.stringify(batch)));
  }else if(typeof globalThis.cavettoEmit==="function"){
    globalThis.cavettoEmit(JSON.stringify(batch));
  }
  if(detachedCandidates.length){
    const list=detachedCandidates;detachedCandidates=[];
    for(let i=0;i<list.length;i++){
      const n=list[i];
      if(n!==root && (!n.parent||!published(n.parent)))pruneDetachedSubtree(n);
    }
  }
  return batch;
}
function normalizeMotionChannel(prop){
  const p=String(prop||"opacity");
  switch(p){
    case "x": case "left": return "left";
    case "y": case "top": return "top";
    case "w": case "width": return "width";
    case "h": case "height": return "height";
    case "rect": case "bounds": return "rect";
    case "point": case "translate": return "point";
    case "radius": case "borderRadius": case "corner_radius": return "corner_radius";
    case "cornerRadii": case "corner_radii": return "corner_radii";
    case "bg": case "background": return "background";
    case "linearGradient": case "linear_gradient": return "linear_gradient";
    case "borderColor": case "border_color": return "border_color";
    case "borderWidth": case "border_width": return "border_width";
    case "boxShadow": case "box_shadow": return "box_shadow";
    case "fontSize": case "font_size": return "font_size";
    case "numericValue": case "numeric_value": return "numeric_value";
    case "pathProgress": case "path_progress": case "path": return "path_progress";
    case "clipRect": case "clip_rect": return "clip_rect";
    case "transform2d": case "transform_2d": return "transform_2d";
    case "transform3d": case "transform_3d": return "transform_3d";
    case "backdropBlur": case "backdrop_blur": return "backdrop_blur";
    case "scrollOffset": case "scroll_offset": return "scroll_offset";
    case "zIndex": case "z_index": return "z_index";
    default: return p;
  }
}
export function toMotionValue(v){
  if(v&&typeof v==="object"&&typeof v.kind==="string")return v;
  if(typeof v==="number")return {kind:"scalar",value:Number(v)};
  if(v&&typeof v==="object"){
    if("r"in v&&"g"in v&&"b"in v)return {kind:"color",r:Number(v.r),g:Number(v.g),b:Number(v.b),a:(v.a===null||v.a===undefined)?1:Number(v.a)};
    if("width"in v&&"height"in v&&"x"in v&&"y"in v)return {kind:"rect",x:Number(v.x),y:Number(v.y),width:Number(v.width),height:Number(v.height)};
    if("x"in v&&"y"in v)return {kind:"point",x:Number(v.x),y:Number(v.y)};
    if("width"in v&&"height"in v)return {kind:"size",width:Number(v.width),height:Number(v.height)};
    if(Array.isArray(v.segments))return {kind:"path_ops",segments:v.segments};
  }
  return {kind:"scalar",value:Number(v??0)};
}
function toSpringPreset(opts){
  if(typeof opts==="string"){
    const k=opts.toLowerCase();
    if(["smooth","snappy","bouncy","interactive","default"].includes(k))return {preset:k};
    return {preset:"default"};
  }
  if(opts&&typeof opts==="object"){
    if(typeof opts.preset==="string")return opts;
    if((opts.durationMs!==null&&opts.durationMs!==undefined)||(opts.duration_ms!==null&&opts.duration_ms!==undefined)||(opts.bounce!==null&&opts.bounce!==undefined)){
      return {preset:"custom",duration_ms:Number(opts.durationMs??opts.duration_ms??450),bounce:Number(opts.bounce??0.05),mass:Number(opts.mass??1.0)};
    }
    if((opts.stiffness!==null&&opts.stiffness!==undefined)||(opts.damping!==null&&opts.damping!==undefined)){
      return {preset:"raw",stiffness:Number(opts.stiffness??240),damping:Number(opts.damping??26),mass:Number(opts.mass??1.0)};
    }
  }
  return {preset:"default"};
}
function toEasing(easing){
  if(!easing)return "ease_out";
  if(Array.isArray(easing)&&easing.length===4)return {cubic_bezier:easing.map(Number)};
  const s=String(easing).toLowerCase().replace(/-/g,"_");
  if(["linear","standard","ease_in","ease_out","ease_in_out"].includes(s))return s;
  return "ease_out";
}
export function registerMotionIdentity(node,opts={}){
  if (node?._sceneToken && node._sceneToken !== sceneToken) return;
  const nid=typeof node==="number"?node:node?.id??null;
  const elementId=String(opts.elementId??node?.attrs?.id??(nid?`node-${nid}`:"root"));
  record(["motion",nid,{
    op:"register_identity",
    identity:{scene_id:String(opts.sceneId??"main"),element_id:elementId,scope_id:opts.scopeId??null,shared_id:opts.sharedId??null},
    source:opts.source??null,
  }]);
}
export function emitMotion(node,opts={}){
  if (node?._sceneToken && node._sceneToken !== sceneToken) return;
  const nid=typeof node==="number"?node:node?.id??null;
  const trackId=String(opts.trackId??opts.track_id??`track-${nid??"global"}-${normalizeMotionChannel(opts.channel??opts.property)}`);
  const actionOp=opts.actionOp??opts.action;
  if(actionOp&&actionOp!=="start"){
    const action=actionOp==="seek"?{seek:{progress:Math.round(Number(opts.progress??0)*1000)}}:String(actionOp);
    record(["motion",nid,{op:"control_track",track_id:trackId,action}]);
    return;
  }
  const channel=normalizeMotionChannel(opts.channel??opts.property??"opacity");
  const elementId=String(opts.elementId??node?.attrs?.id??(nid?`node-${nid}`:"global"));
  let driver;
  if(opts.keyframes&&Array.isArray(opts.keyframes)){
    driver={kind:"keyframes",duration_ms:Math.max(1,Math.round(Number(opts.durationMs??opts.duration??300))),stops:opts.keyframes.map((s)=>({offset:Number(s.offset),value:toMotionValue(s.value),easing:toEasing(s.easing)}))};
  }else if(opts.spring||(typeof opts.easing==="string"&&opts.easing.toLowerCase()==="spring")||opts.preset){
    driver={kind:"spring",preset:toSpringPreset(opts.spring??opts.preset??"default")};
  }else if(opts.decay){
    driver={kind:"decay",config:opts.decay,initial_velocity:(opts.initialVelocity??[0]).map(Number)};
  }else{
    driver={kind:"tween",duration_ms:Math.max(0,Math.round(Number(opts.durationMs??opts.duration??180))),easing:toEasing(opts.easing)};
  }
  record(["motion",nid,{
    op:"submit_track",
    track:{
      track_id:trackId,
      identity:{scene_id:String(opts.sceneId??"main"),element_id:elementId,scope_id:opts.scopeId??null,shared_id:opts.sharedId??null},
      channel,
      driver,
      from:toMotionValue(opts.from??0),
      to:toMotionValue(opts.to??1),
      initial_velocity:Array.isArray(opts.initialVelocity)?opts.initialVelocity.map(Number):[],
      interruption:opts.interruption??"retarget_preserve_velocity",
      composition:opts.composition??"replace",
      priority:Number(opts.priority??0),
      delay_ms:Math.max(0,Math.round(Number(opts.delayMs??0))),
      repeat_count:(opts.repeatCount!==null&&opts.repeatCount!==undefined)?Number(opts.repeatCount):null,
      auto_reverse:Boolean(opts.autoReverse??false),
      declared_fallback:opts.declaredFallback??null,
      group_id:opts.groupId??null,
      source:opts.source??null,
    }
  }]);
}
export function registerMotionGroup(opts = {}) {
  const node = opts.node;
  if (node && node._sceneToken !== sceneToken) return;
  const command = {
    op: "register_group",
    group: {
      group_id: String(opts.groupId ?? "group"),
      kind: opts.kind ?? {kind: "parallel"},
      track_ids: Array.isArray(opts.trackIds) ? opts.trackIds.map(String) : [],
      child_groups: Array.isArray(opts.childGroups) ? opts.childGroups.map(String) : [],
      completed: false,
    },
  };
  if (node) {
    groupDeclarations.set(node, command);
    if (!published(node)) return;
  }
  record(["motion", node?.id ?? null, command]);
}
export function emitSharedTransition(opts={}){
  const nid=opts.nodeId??null;
  record(["motion",nid,{
    op:"shared_transition",
    session_id:String(opts.sessionId??`shared-${opts.sharedId}-${Date.now()}`),
    shared_id:String(opts.sharedId),
    source_element_id:String(opts.sourceElementId),
    target_element_id:String(opts.targetElementId),
    proxy_kind:opts.proxyKind??"live_proxy",
    preset:toSpringPreset(opts.spring??opts.preset??"smooth"),
  }]);
}
// A SharedElement ref can settle before attach, or its ancestor can move in
// this batch. Choose automatic pairs only when both still belong to the root.
// Persistent entries are keyed by node ID and retire with their owner.
function pairSharedEndpoints() {
  if (!dirtySharedEndpoints) return;
  dirtySharedEndpoints = false;
  const previous = new Map();
  for (const [id, endpoint] of sharedEndpoints) {
    const node = nodeMap.get(id);
    let owner = node;
    while (owner?.parent) owner = owner.parent;
    const { sharedId, elementId, proxyKind, preset } = endpoint.declaration;
    if (!node || owner !== root || node.attrs?.id !== elementId ||
        (node.attrs.sharedId ?? node.attrs.shared_id) !== sharedId) {
      sharedEndpoints.delete(id);
      continue;
    }
    const source = previous.get(sharedId);
    if (endpoint.pending && source && source !== elementId) {
      emitSharedTransition({
        proxyKind,
        preset,
        nodeId: id,
        sharedId,
        sourceElementId: source,
        targetElementId: elementId,
      });
    }
    endpoint.pending = false;
    previous.set(sharedId, elementId);
  }
}

function publishShared(id, declaration) {
  registerMotionIdentity(id, declaration);
  sharedEndpoints.delete(id);
  if (id == null || !declaration.sharedId?.trim() || declaration.autoTransition === false) return;
  sharedEndpoints.set(id, { declaration, pending: true });
  dirtySharedEndpoints = true;
}

export function registerSharedElement(node, opts = {}) {
  if (node?._sceneToken && node._sceneToken !== sceneToken) return;
  const nid = typeof node === "number" ? node : node?.id ?? null;
  const owner = typeof node === "number" ? nodeMap.get(nid) : node;
  const declaration = {
    elementId: String(opts.elementId ?? owner?.attrs?.id ?? (nid ? `node-${nid}` : "shared")),
    sharedId: opts.sharedId ? String(opts.sharedId) : null,
    sceneId: opts.sceneId,
    scopeId: opts.scopeId,
    source: opts.source,
    autoTransition: opts.autoTransition,
    proxyKind: opts.proxyKind ?? "live_proxy",
    preset: opts.spring ?? opts.preset ?? "smooth",
  };
  if (owner) {
    sharedDeclarations.set(owner, declaration);
    if (!published(owner)) return;
  }
  publishShared(nid, declaration);
}

export function evictMotionElement(node, elementId, reason = "unmounted") {
  if (node?._sceneToken && node._sceneToken !== sceneToken) return;
  const nid = typeof node === "number" ? node : node?.id ?? null;
  const key = String(elementId);
  const owner = typeof node === "number" ? nodeMap.get(nid) : node;
  if (nid == null) {
    for (const current of nodeMap.values()) {
      if (sharedDeclarations.get(current)?.elementId === key) {
        sharedDeclarations.delete(current);
        sharedEndpoints.delete(current.id);
      }
    }
  } else {
    if (sharedDeclarations.get(owner)?.elementId === key) sharedDeclarations.delete(owner);
    if (sharedEndpoints.get(nid)?.declaration.elementId === key) sharedEndpoints.delete(nid);
    if (owner && !published(owner)) return;
  }
  record(["motion", nid, { op: "evict_element", element_id: key, reason: String(reason) }]);
}
export function updateMotionEnvironment(opts={}){
  record(["motion",null,{
    op:"update_environment",
    reduce_motion:(opts.reduceMotion!==null&&opts.reduceMotion!==undefined)?{enabled:Boolean(opts.reduceMotion),crossfade_max_ms:Number(opts.crossfadeMaxMs??140)}:null,
  }]);
}
export function attach(parent,node,before=null){
  if(parent._sceneToken!==sceneToken||node._sceneToken!==sceneToken)throw Error("Cannot mount nodes from another Scene");
  if(node===root)throw Error("Cannot reparent the Scene root");
  if(node.type==="fragment"){for(const child of [...node.children])attach(parent,child,before);return;}
  // Solid's keyed reconciliation may insert an existing node before itself.
  if(node===before && node.parent===parent)return;
  if(before!==null && before.parent!==parent)throw Error("Anchor not in target parent");
  if(node===parent)throw Error("Self-parenting");
  if(node._first!==null){for(let p=parent;p;p=p.parent)if(p===node)throw Error("Cycle");}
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
  parent._children=null;
  if(published(parent)){
    publishSubtree(node);
    record(["insert",parent.id,node.id,before?.id??null]);
  }
}
export function detach(node){
  if(!node.parent)return;
  const p=node.parent;
  const prev=node._prev,next=node._next;
  if(prev)prev._next=next;else p._first=next;
  if(next)next._prev=prev;else p._last=prev;
  node._prev=null;node._next=null;node.parent=null;
  p._children=null;
  if(published(p)){
    record(["remove",p.id,node.id]);
    detachedCandidates.push(node);
  }
}
export function changeText(node,value){const text=typeof value==="string"?value:String(value);if(text!==node.data){node.data=text;if(published(node))record(["text",node.id,text]);}}
export function setAttr(node,key,value){
  const attrs=node.attrs||(node.attrs={});
  if(Object.prototype.hasOwnProperty.call(attrs,key)){
    const prev=attrs[key];
    if(prev===value||deepEqual(prev,value))return;
  }
  attrs[key]=value;if(published(node))record(["attr",node.id,key,scalar(value)]);
}
export function removeAttr(node,key){
  const attrs=node.attrs;
  if(!attrs||!Object.prototype.hasOwnProperty.call(attrs,key))return;
  delete attrs[key];if(published(node))record(["attr",node.id,key,null]);
}
export function setListener(node,type,handler,enabled=true){
  if(enabled&&typeof handler!=="function")throw TypeError("An event listener must be a function");
  const listeners=node.listeners||(node.listeners={});
  let set=listeners[type];
  if(!set){if(!enabled)return;set=listeners[type]=new Set();}
  const wasEnabled=set.size>0;
  if(enabled){
    set.add(handler);
  }else{
    set.delete(handler);
  }
  const nowEnabled=set.size>0;
  if(published(node)&&nowEnabled!==wasEnabled)record(["event",node.id,type,nowEnabled]);
}
export function swapListener(node,type,prevHandler,nextHandler){
  if(typeof prevHandler==="function"&&typeof nextHandler==="function"){
    const set=node.listeners?.[type];
    if(set&&set.has(prevHandler)){
      set.delete(prevHandler);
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
  for(let c=node._first;c;c=c._next){const x=findById(c,id);if(x)return x;}return null;
}
// An explicit null denotes an anonymous listener. A numeric-only call can
// omit the field, so remember the resolved identity privately on its event.
const resolvedPublicId=Symbol("resolvedPublicId");
function listenerId(node){
  const attrs=node?.attrs;
  return attrs?.id||attrs?.testId||attrs?.testid||null;
}
function eventPublicId(event){
  if(event?.publicId!==undefined)return event.publicId;
  if(event?.public_id!==undefined)return event.public_id;
  return event?.[resolvedPublicId];
}
// Acknowledge a native edit in the same batch as the controlled value. A
// delayed JS turn can otherwise replace a more recent local edit. Epochs belong
// to one mounted field and must never propagate to its ancestors or a new field
// which happens to reuse a public ID.
function acceptInput(node,ev){
  const epoch=ev.inputEpoch??ev.input_epoch;
  if(epoch==null||epoch===0||ev.phase==="bubble"||ev.phase==="capture")return true;
  if(node.name!=="input"&&node.name!=="textarea")return true;
  if(!Number.isSafeInteger(epoch)||epoch<1||epoch<=(node.attrs.inputEpoch??0))return false;
  if(typeof (ev.value??ev.text)!=="string")return false;
  const publicId=eventPublicId(ev);
  if(publicId!==undefined&&publicId!==listenerId(node))return false;
  let owner=node;
  while(owner.parent)owner=owner.parent;
  if(!root||owner!==root)return false;
  setAttr(node,"inputEpoch",epoch);
  return true;
}
// Numeric ids identify listener registrations. A bubble can originate on a
// descendant without a handler of its own. Recheck the live path because a
// preceding callback may have detached a node or removed a registration.
function activePath(target,current,publicId){
  if(publicId!==undefined&&publicId!==listenerId(current))return false;
  let found=false;
  for(let node=target;node;node=node.parent){
    const attrs=node.attrs;
    if(attrs?.disabled===true||attrs?.disabled==="true"||
       attrs?.hidden===true||attrs?.hidden==="true"||attrs?.display==="none"||attrs?.open===false)return false;
    if(node===current)found=true;
    if(node===root)return found;
  }
  return false;
}
// A control may flush queued state before acting on an event that was already dispatched.
export function isCurrentEvent(event){
  return activePath(event?.target,event?.currentTarget??event?.target,eventPublicId(event));
}
export function dispatchHostEvent(payload){
  const list=Array.isArray(payload)?payload:[payload];
  let stopped=false,lastTarget=null,lastType="",invoked=false;
  for(const ev of list){
    if(!ev)continue;
    const evType=ev.eventType??ev.event_type??ev.type??"click";
    if(evType==="__cavetto_matched_init"&&typeof globalThis.__cavettoMatchedInit==="function"){
      globalThis.__cavettoMatchedInit();
      invoked=true;
      continue;
    }
    if(evType==="__cavetto_matched_step"&&typeof globalThis.__cavettoMatchedStep==="function"){
      globalThis.__cavettoMatchedStep(ev.sequence??ev.value??1);
      invoked=true;
      continue;
    }
    if(evType==="__cavetto_bench_step"&&typeof globalThis.__cavettoBenchStep==="function"){
      globalThis.__cavettoBenchStep(ev.text??"",ev.sequence??0);
      invoked=true;
      continue;
    }
    const targetId=ev.targetNodeId??ev.target_node_id;
    const publicId=eventPublicId(ev);
    const node=targetId!=null?findByNumericId(targetId):(publicId?findById(root,publicId):null);
    if(!node)continue;
    const origin=ev.originNodeId??ev.origin_node_id;
    if(origin!=null&&(ev.phase!=="bubble"||origin===node.id))continue;
    const legacyBubble=origin==null&&ev.phase==="bubble"&&lastType===evType&&lastTarget;
    const target=origin==null?(legacyBubble||node):findByNumericId(origin);
    if(ev.phase!=="bubble"||lastTarget!==target||lastType!==evType)stopped=false;
    lastTarget=target;
    lastType=evType;
    if(stopped||!activePath(target,node,publicId))continue;
    const handlers=node.listeners?.[evType];
    if(!handlers||handlers.size===0)continue;
    if(evType==="input"&&!acceptInput(node,ev)){stopped=true;continue;}
    const eventObj={
      ...ev,
      type:evType,
      target,
      currentTarget:node,
      stopPropagation(){stopped=true;},
    };
    if(publicId===undefined)eventObj[resolvedPublicId]=listenerId(node);
    for(const cb of [...handlers]){
      if(!handlers.has(cb))continue;
      cb(eventObj);
      invoked=true;
    }
  }
  return invoked;
}
globalThis.__cavettoDispatchEvent=dispatchHostEvent;
export function dispatchEvent(id,type="click"){
  const node=findById(root,id);
  if(!node)throw Error("Event target not found: "+id);
  const handlers=node.listeners?.[type];
  if(!handlers||handlers.size===0)throw Error("No event listener for "+type);
  for(const callback of [...handlers])callback({type,target:node,publicId:id});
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

// The browser motion benchmark imports this module without a Node process.
// Application and SDK builds substitute NODE_ENV before the script reaches the host.
const dev = globalThis.process?.env?.NODE_ENV !== "production" ? {
  boundaries: new Map(),
  providers: new Map(),
  stores: new Map(),
  overrides: new Map(),
} : undefined;

export function registerHmrBoundary(moduleId, opts = {}) {
  if (!dev) return;
  const entry = {
    moduleId: String(moduleId),
    accept: typeof opts.accept === "function" ? opts.accept : null,
    dispose: typeof opts.dispose === "function" ? opts.dispose : null,
    statePolicy: String(opts.statePolicy ?? "preserve"),
    revision: Number(opts.revision ?? 1),
  };
  dev.boundaries.set(entry.moduleId, entry);
  return entry;
}

function applyHmr(moduleId, codeRevision) {
  const b = dev.boundaries.get(String(moduleId));
  if (!b || !b.accept) {
    return {
      ok: false,
      moduleId: String(moduleId),
      error: "module has no accepted HMR boundary",
    };
  }
  let cleanupData = null;
  if (b.dispose) {
    cleanupData = b.dispose();
  }
  b.revision += 1;
  const res = b.accept({ codeRevision, moduleRevision: b.revision, cleanupData });
  if (typeof globalThis.__cavettoTick === "function") globalThis.__cavettoTick();
  else flush();
  return {
    ok: true,
    moduleId: b.moduleId,
    moduleRevision: b.revision,
    codeRevision,
    statePolicy: b.statePolicy,
    preserved: b.statePolicy === "preserve",
    detail: res ?? null,
  };
}

export function registerDebugProvider(providerId, handlers) {
  dev?.providers.set(String(providerId), handlers);
}

function readProviders(providerId = null) {
  if (providerId !== null && providerId !== undefined && providerId !== "") {
    const p = dev.providers.get(String(providerId));
    if (!p) throw Error("unknown debug provider: " + providerId);
    return JSON.stringify({
      provider_id: String(providerId),
      fields: typeof p.fields === "function" ? p.fields() : (p.fields ?? []),
      values: p.read ? p.read() : {},
    });
  }
  const out = [];
  for (const [pid, p] of dev.providers.entries()) {
    out.push({
      provider_id: pid,
      fields: typeof p.fields === "function" ? p.fields() : (p.fields ?? []),
      values: p.read ? p.read() : {},
    });
  }
  return JSON.stringify(out);
}

function editProvider(providerIdOrJson, field, valueJson) {
  let pid = providerIdOrJson;
  let fld = field;
  let val = valueJson;
  if (field === undefined && providerIdOrJson && typeof providerIdOrJson === "object") {
    pid = providerIdOrJson.providerId;
    fld = providerIdOrJson.field;
    val = providerIdOrJson.value;
  } else if (field === undefined && typeof providerIdOrJson === "string" && providerIdOrJson.trim().startsWith("{")) {
    const parsed = JSON.parse(providerIdOrJson);
    pid = parsed.providerId;
    fld = parsed.field;
    val = parsed.value;
  }
  const p = dev.providers.get(String(pid));
  if (!p || !p.write) throw Error("provider not writable: " + pid);
  const decoded = typeof val === "string" ? (() => { try { return JSON.parse(val); } catch { return val; } })() : val;
  const readback = p.write(String(fld), decoded);
  if (typeof globalThis.__cavettoTick === "function") globalThis.__cavettoTick();
  else flush();
  return JSON.stringify({ provider_id: String(pid), field: String(fld), readback });
}

export function registerDebugStore(storeId, handlers) {
  dev?.stores.set(String(storeId), handlers);
}

function dispatchStoreAction(storeIdOrJson, actionJson) {
  let sid = storeIdOrJson;
  let act = actionJson;
  if (actionJson === undefined && storeIdOrJson && typeof storeIdOrJson === "object") {
    sid = storeIdOrJson.storeId ?? "default";
    act = storeIdOrJson.action;
  } else if (actionJson === undefined && typeof storeIdOrJson === "string" && storeIdOrJson.trim().startsWith("{")) {
    const parsed = JSON.parse(storeIdOrJson);
    sid = parsed.storeId ?? "default";
    act = parsed.action;
  }
  const st = dev.stores.get(String(sid));
  if (!st || !st.dispatch) throw Error("unknown debug store: " + sid);
  const action = typeof act === "string" ? JSON.parse(act) : act;
  const dispatched = st.dispatch(action);
  if (typeof globalThis.__cavettoTick === "function") globalThis.__cavettoTick();
  else flush();
  const state = st.getState ? st.getState() : null;
  return JSON.stringify({ store_id: String(sid), dispatched, state });
}

function installHostOverride(argJson) {
  const parsed = typeof argJson === "string" ? JSON.parse(argJson) : (argJson || {});
  const id = String(
    parsed.override_id ||
      parsed.overrideId ||
      parsed.fixtureId ||
      parsed.port_id ||
      parsed.portId ||
      `ov-${dev.overrides.size + 1}`
  );
  dev.overrides.set(id, parsed);
  return JSON.stringify({ installed: true, id, count: dev.overrides.size });
}

function removeHostOverride(idOrJson) {
  let id = "";
  if (idOrJson && typeof idOrJson === "object") {
    id = String(idOrJson.id || idOrJson.override_id || idOrJson.overrideId || idOrJson.fixtureId || "");
  } else {
    id = String(idOrJson || "");
    if (id.trim().startsWith("{")) {
      const p = JSON.parse(id);
      id = String(p.id || p.override_id || p.overrideId || p.fixtureId || "");
    }
  }
  const removed = dev.overrides.delete(id);
  return JSON.stringify({ removed, id, count: dev.overrides.size });
}

export function getActiveHostOverride(portOrFixtureId) {
  if (!dev) return null;
  const key = String(portOrFixtureId || "");
  if (dev.overrides.has(key)) return dev.overrides.get(key);
  for (const ov of dev.overrides.values()) {
    if (ov && (ov.port_id === key || ov.portId === key || ov.fixtureId === key)) {
      return ov;
    }
  }
  return null;
}

// Only a debug Host drains these requests after the current VM turn.
const dependencyCalls = new Map();
let dependencySequence = 0;
let dependencyReady = false;
export function consumeHostOverride(port, signal) {
  if (!dev || !getActiveHostOverride(port)) return Promise.resolve(null);
  if (!dependencyReady || port !== "settings.storage" || dependencyCalls.size >= 16 || signal?.aborted) return Promise.reject(new Error("DEPENDENCY_UNAVAILABLE"));
  return new Promise((resolve, reject) => {
    const id = ++dependencySequence;
    const cancel = () => { dependencyCalls.delete(id); reject(new Error("DEPENDENCY_CANCELLED")); };
    dependencyCalls.set(id, {port, resolve: value => { signal?.removeEventListener("abort", cancel); resolve(value); }, reject: error => { signal?.removeEventListener("abort", cancel); reject(error); }, sent:false});
    signal?.addEventListener("abort", cancel, {once:true});
  });
}
function takeDependencyCalls() {
  const requests=[];
  for (const [id, call] of dependencyCalls) if (!call.sent) { call.sent=true; requests.push({id,port:call.port}); }
  return JSON.stringify(requests);
}
function resolveDependencyCall(value) {
  const call=dependencyCalls.get(value.id); if (!call) return JSON.stringify({resolved:false});
  dependencyCalls.delete(value.id);
  if (value.error) call.reject(new Error(String(value.error))); else call.resolve(value.value ?? null);
  return JSON.stringify({resolved:true});
}
function rejectDependencyCalls() {
  dependencyReady=false;
  for (const call of dependencyCalls.values()) call.reject(new Error("DEPENDENCY_CONTEXT_CLOSED"));
  dependencyCalls.clear();return JSON.stringify({closed:true});
}

// Keep the guard inline so esbuild drops the handlers even in unminified SDK chunks.
if (globalThis.process?.env?.NODE_ENV !== "production") {
  globalThis.__cavettoHmr = { boundaries: dev.boundaries, register: registerHmrBoundary };
  globalThis.__cavettoHmrApply = applyHmr;
  globalThis.__cavettoReadProviders = readProviders;
  globalThis.__cavettoEditProvider = editProvider;
  globalThis.__cavettoDispatchStoreAction = dispatchStoreAction;
  globalThis.__cavettoSetDependencyBridge = value => { dependencyReady=value?.enabled === true; return JSON.stringify({enabled:dependencyReady}); };
  globalThis.__cavettoTakeDependencyCalls = takeDependencyCalls;
  globalThis.__cavettoResolveDependencyCall = resolveDependencyCall;
  globalThis.__cavettoRejectDependencyCalls = rejectDependencyCalls;
  globalThis.__cavettoHostOverrides = dev.overrides;
  globalThis.__cavettoInstallHostOverride = installHostOverride;
  globalThis.__cavettoRemoveHostOverride = removeHostOverride;
}

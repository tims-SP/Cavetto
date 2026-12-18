// Spec: docs/specs/scene-and-host.md (CON-SOLID-RENDERER, CTR-HOST-CONTRACT-0.1, CTR-SPIDERMONKEY-RUNTIME)
import {createSignal,For,Repeat,Show} from "solid-js";

type DriveOp = "counter"|"window"|"theme"|"reorder"|"collapse";

declare global {
  var __cavettoDrive: ((op: DriveOp, value: unknown) => void) | undefined;
}

export default function App(){
 const [count,setCount]=createSignal(0);
 const [clicks,setClicks]=createSignal(0);
 const [start,setStart]=createSignal(0);
 const [theme,setTheme]=createSignal("light");
 const [expanded,setExpanded]=createSignal(false);
 const [order,setOrder]=createSignal(Array.from({length:1000},(_,i)=>i));
 globalThis.__cavettoDrive=(op,value)=>{
   if(op==="counter")setCount(Number(value));
   else if(op==="window")setStart(Number(value));
   else if(op==="theme")setTheme(String(value));
   else if(op==="reorder"){setExpanded(true);setOrder((v)=>[...v].reverse());}
   else if(op==="collapse")setExpanded(false);
   else throw Error("Unknown operation "+String(op));
 };
 return <panel id="app" theme={theme()}>
   <label id="counter">Count: {count()}</label>
   <button id="event-button" onClick={()=>setClicks(v=>v+1)}>Clicks: {clicks()}</button>
   <Show
     when={expanded()}
     fallback={<list id="tracks"><Repeat count={48} from={start()} children={(i: number)=>
       <row id={"track-"+i}>{"Track "+i}</row>
     }/></list>}
     children={<list id="reorder"><For each={order()} children={(id: number)=><row id={"order-"+id}>{"Row "+id}</row>}/></list>}
   />
 </panel>;
}

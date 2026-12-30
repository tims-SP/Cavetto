const facts = {}, check = (condition, key) => {if(!condition) throw new Error(key);};
const get = (resp, label) => {check(resp?.ok === true && resp?.data, label); return resp.data;};
const closed = (resp, code) => {check(resp?.ok === false && resp?.error?.code === code, "incorrect rejection"); return code;};
const id = "theme-toggle-btn";
function button(s){
  check(s.gcp.root.id===id && s.boundsConsistent===true && s.frameId,"button");
  const json = JSON.stringify(s.gcp.root);
  const choices=["Light Mode","Dark Mode"].filter(text=>json.includes(text));
  check(choices.length===1,"title");
  return choices[0];
}
function checkedRun(response,status,expected){
  const data=get(response,"inspect");
  check(data.run.status===status && data.attempts.length===1 && data.attempts[0].status===status,"run");
  check(data.steps.length===expected.length && data.attempts[0].attempt_index===1,"attempt");
  check(data.steps.every((s,i)=>s.run_id===data.run.run_id && s.attempt_id===data.attempts[0].attempt_id && s.label===expected[i] && s.status===status),"step");
  return {run:status,attempts:data.attempts.length,steps:data.steps.length};
}
const dataDir=fs.mkdtempSync(path.join(os.tmpdir(),"sdk-test-"));
let phase="start";
try{
  await withHost(dataDir, async sdk=>{
    phase="capabilities";
    const status=get(await sdk.status(),"status"),caps=get(await sdk.sessionCapabilities(),"inventory");
    check(status.target.backend==="rune"&&status.target.execution_mode==="native-window","target");
    check(caps.backend==="rune" && caps.framework==="solid" && caps.target_os==="linux"&&caps.build_profile==="debug","capability platform");
    facts.capabilityCount=caps.capabilities.length;
    facts.reported={};
    for (const key of ["live_session","test_run_step","debugger_pause_scope","debugger_eval_in_frame","fresh_vm_replay","recording_capture"]){
      const rows=caps.capabilities.filter(x=>x.capability===key);
      check(rows.length===1&&typeof rows[0].supported==="boolean","capability missing");
      facts.reported[key]=rows[0].supported;
    }
    check(facts.reported.live_session && facts.reported.test_run_step,"missing required capabilities");
    let before,after,rev,input;
    phase="debug-first-start";
    const passed=await sdk.runDebugFirstTest({suiteName:"installed-sdk",testName:"button"},async({step})=>{
      await step("observe",async()=>{
        phase="observe";
        const initial=get(await sdk.observe(),"ui.observe");
        check(initial.nodeCount>=5,"scene");
        facts.nodes=initial.nodeCount;
        before=get(await sdk.observe({rootId:id}),"button observe");
        facts.before={title:button(before),revision:before.renderedSceneRevision,frame:before.observation.frame_seq};
      });
      await step("act",async()=>{
        phase="act";
        input=get(await sdk.act(id),"button act");
        check(input.receipt.overall_ok===true && input.outcome.eventDispatched===true,"dispatch");
        rev=input.outcome.sceneRevision;
        check(rev>before.renderedSceneRevision && rev===input.sceneRevision,"revision");
        phase="trace";
        const dispatch=await sdk.traceHostInput(input);
        check(dispatch.sessionId===status.target.session_id && dispatch.generationId===status.target.generation_id,"binding");
        check(dispatch.inputKind==="click" && dispatch.targetId===id && dispatch.backend==="rune","target");
        check(["FrameworkFlushComplete","SceneCommitComplete"].every(k=>input.receipt.stages[k]?.status==="complete"),"commit");
        facts.sameSessionAndGeneration=true;
        facts.routed=id;
      });
      await step("paint",async()=>{
        phase="paint";
        const end=Date.now()+8000;
        do {
          after=get(await sdk.observe({rootId:id}),"observed");
          check(after.renderedSceneRevision<=rev,"overwritten");
          if (after.renderedSceneRevision===rev && after.boundsConsistent && after.frameId) break;
          await new Promise(resolve=>setTimeout(resolve,40));
        }while(Date.now()<end);
        check(after.renderedSceneRevision===rev && after.frameId && after.frameId!==before.frameId && after.observation.frame_seq>before.observation.frame_seq,"stale");
        check(after.observation.generation_id===before.observation.generation_id && after.observation.window_id===before.observation.window_id,"drift");
        const {outcome,receipt}=input;
        for(const phaseName of ["FrameComplete","LayoutComplete"]){
          const stage=receipt.stages[phaseName];check(stage?.scene_revision===rev,"phase revision");
          check(outcome.frameChanged
            ? stage.status==="complete" && !!outcome.frameId && stage.frame_id===outcome.frameId
            : stage.status==="pending" && stage.frame_id===null && outcome.frameId!==after.frameId,"phase status");
          facts[phaseName]=stage.status;
        }
        facts.after={title:button(after),revision:after.renderedSceneRevision,frame:after.observation.frame_seq};
        check(facts.after.title!==facts.before.title,"effect");
      });
      phase="debug-first-end";
    });
    facts.passed=checkedRun(passed,"passed",["observe","act","paint"]);
    phase="errors";
    facts.missingRoute=closed(await sdk.call("test_control.route.navigate",{routeId:"missing-tab"}),"UNSUPPORTED_CAPABILITY");
    facts.missingRoot=closed(await sdk.observe({rootId:"missing-test-element"}),"NODE_NOT_FOUND");
    facts.missingRestart=closed(await sdk.runScenario(scenario),"UNSUPPORTED_CAPABILITY");
    phase="caught-failure";
    const controlled=await sdk.runDebugFirstTest({suiteName:"installed-sdk",testName:"intended failure"},async({step})=>{
      await assert.rejects(step("controlled",async()=>{throw new Error("expected step failure");}),/^Error: expected step failure$/);
    });
    facts.controlled=checkedRun(controlled,"failed",["controlled"]);
    phase="cleanup";
  });
  console.log(JSON.stringify({ok:true,facts}));
} catch(error) {
  const approved=["inventory","target","capability platform","capability missing","missing required capabilities","scene","button","title","button observe","dispatch","revision","binding","target","commit","overwritten","stale","drift","phase revision","phase status","effect","incorrect rejection","inspect","run","attempt","step"];
  console.log(JSON.stringify({ok:false,phase,reason:approved.includes(error.message)?error.message:"unclassified",facts}));
  process.exitCode=1;
} finally {fs.rmSync(dataDir,{recursive:true,force:true,maxRetries:10,retryDelay:150});}

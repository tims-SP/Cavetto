"use strict";
/** @param {string} id */
function $(id) {
  const element = document.getElementById(id);
  if (!element) throw new Error(`Missing dashboard element ${id}`);
  return element;
}
const data = JSON.parse($("payload").textContent);
const groups = data.groups;
const byName=new Map(groups.map(g=>[g.name,g]));
const captures=groups.filter(g=>g.outcome.commit);
const pending = Object.entries(data.counts).reduce((total, [state, count]) =>
  state === "done" || state === "stale" ? total : total + count, 0);
const work=data.catalog.filter(t=>t.ready==="ready");
const ready = groups.flatMap(g => g.stage === "active" ? g.nodes : []).filter(t => t.state === "ready" && !t.wait.length);
const set=(k,v)=>{$(k).textContent=v};
/** @type {Readonly<Record<string, string>>} */
const names={done:"执行完成",active:"待推进",ready:"就绪",blocked:"阻塞",paused:"已暂停",stale:"已废弃",waiting:"等子任务",running:"运行中",expired:"已过期",unconfirmed:"租约未知",review:"待复查",incomplete:"待补验",failed:"未通过",passed:"通过",skipped:"跳过",detected:"已识别",survived:"未识别",inconclusive:"需核对",dependencies:"等依赖",environment:"等环境",repair:"建议修复",pass:"局部通过"};
function make(tag,cls,label){
  const e=document.createElement(tag);
  if(cls)e.className=cls;
  if(label!==undefined)e.textContent=String(label);
  return e;
}
function badge(state,caption){return make("span","pill "+String(state).replace(/[^a-z-]/g,""),caption||names[state]||state)}
/** @param {{stage: string, counts: Readonly<Record<string, number>>}} group */
function batchBadge(group) {
  return badge(group.stage, group.stage === "active" && group.counts.running ? "进行中" : null);
}
/** @param {string} id @param {readonly string[]} values */
function breakdown(id, values) {
  $(id).replaceChildren(...values.map(value => make("span", "", value)));
}
function button(cls,label,action){const e=make("button",cls,label);e.type="button";e.addEventListener("click",action);return e}
function row(...nodes){const e=make("div","row");e.append(...nodes);return e}
function progress(g){
  const m=make("div","progress"), total=g.nodes.length;
  for(const [tag,k] of [["i","done"],["b","running"],["em","blocked"]]){
    const el=make(tag);el.style.width=(100*(g.counts[k]||0)/Math.max(1,total))+"%";m.append(el);
  }
  m.setAttribute("aria-hidden","true");
  return m;
}
function showOrdinary(){
  const pool=data.ordinary_summary;
  if(!pool)return;
  set("ordinaryTotal",pool.total);
  set("ordinaryDone",pool.done);
  set("ordinaryWaiting",pool.waiting);
  set("ordinaryRunning",pool.unconfirmed&&!pool.running?"—":pool.running);
  set("ordinaryBlocked",pool.blocked);
  const notes=["截至快照保留的全部普通任务，收回仅表示交件，产品验收另计。"];
  if(pool.expired)notes.push("租约过期 "+pool.expired);
  if(pool.unconfirmed)notes.push("租约期限未核实 "+pool.unconfirmed);
  if(pool.other)notes.push("其他状态 "+pool.other);
  if(pool.last_claim!=null){
    notes.push("近一小时有领取记录 "+pool.claimed_hour+" 项",
      "最近领取 "+new Date(pool.last_claim*1000).toLocaleString("zh-CN",{hour12:false}));
  }else{
    notes.push("无可核对的领取时间记录");
  }
  breakdown("ordinaryMeta",notes);
  $("ordinary").hidden=false;
}
function init(){
  showOrdinary();
  set("revision","候选 "+data.revision.substring(0,12)+"　·　基线 "+data.base.substring(0,12));
  set("generated",new Date(data.now*1000).toLocaleString("zh-CN",{hour12:false}));
  set("active",data.active+" / "+data.limit);
  $("active").title=data.active>data.limit?"当前租约超过调度目标，等待在途任务结束":
    (data.base_limit?"起始 "+data.base_limit+(data.adaptive_max==="auto"?"，自动模式按剩余资源调节上限":"，配置上限 "+data.adaptive_max):"当前任务与调度目标");
  set("peak",data.lease_peak??"—");
  for(let i=0;i<Math.max(data.active,data.limit);i++)$("slots").append(make("span",i<data.active?"on":""));
  const roles = data.active_by_role;
  if (roles) {
    breakdown("roles", [`开发 ${roles.development}`, `验证 ${roles.verification}`, `复核 ${roles.review}`, `其他 ${roles.other}`]);
  } else {
    set("roles", "角色分项未记录");
  }
  const models = data.provider.leases;
  const known = Number.isSafeInteger(models) && models >= 0 && models <= data.active;
  breakdown("mix", [`模型租约 ${known ? models : "—"}`, `其余 ${known ? data.active - models : "—"}`, `过期 ${data.expired}`]);
  set("live", pending);
  const dispatch=data.dispatch;
  if(dispatch){
    const reasons=Object.entries(dispatch.waits).map(([reason,count])=>admissionReasons[reason]+" "+count);
    for(const [vote,count] of Object.entries(dispatch.pressure)){
      reasons.push("其中前台观察到"+admissionVotes[vote]+" "+count);
    }
    if(dispatch.no_pending)reasons.push("暂无待派节点");
    if(dispatch.unobserved)reasons.push("缺少近期调度记录 "+dispatch.unobserved);
    if(dispatch.unstarted)reasons.push("登记待启动 "+dispatch.unstarted);
    if(reasons.length)breakdown("dispatch",["本库待派",...reasons]);
  }
  breakdown("held", [`已执行 ${data.counts.done ?? 0}`, `无前置就绪 ${ready.length}`, `阻塞 ${data.counts.blocked ?? 0}`]);
  set("tasks",data.catalog.length);set("blocked","可推进 "+work.length+" · 等待 "+(data.catalog.length-work.length));
  set("commits",captures.length);set("base","基线 "+data.base+"　候选 "+data.revision);
  const limit=data.provider, gate=!!limit.failures;
  const first=groups.find(g=>g.stage==="incomplete"&&!g.follow);
  const clause=first?"　"+first.name+" 尚缺 "+first.outcome.skipped.join("、")+" 验收。":"";
  $("notice").className=gate?"incomplete":"ok";
  const waiting=limit.probing?"单次探测正在运行":limit.until>data.now?"下一次探测最早在 "+new Date(limit.until*1000).toLocaleTimeString("zh-CN",{hour12:false}):"已到探测时间";
  const route=limit.name+" · "+limit.model+"　";
  const cause=({rolling:"已达到 5 小时额度",weekly:"已达到周额度",monthly:"已达到月额度"})[limit.meter] ||
    (limit.cause==="429"?"触发限流":limit.cause==="network"?"传输异常":"需要检查访问条件");
  set("routeStatus",route+(gate?"模型通道"+cause+"，"+waiting+"。本地任务可继续。":"未记录模型退避。")+clause);
  function history(label,stats){
    if(stats?.calls==null)return label+"缺少计时记录";
    if(!stats.calls)return label+"暂无符合条件的调用";
    function value(n,unit=""){
      if(!Number.isFinite(n))return "—";
      return (n>0&&n<0.001?"<0.001":n.toLocaleString("zh-CN",{maximumFractionDigits:3}))+unit;
    }
    return [label+" · 已结束 "+stats.calls+" 次",
      "平均并发 "+value(stats.mean_active),
      "峰值 "+value(stats.peak)+"（累计 "+value(stats.peak_seconds," 秒")+"）",
      "忙碌 "+value(stats.busy_seconds," 秒"),
      "忙碌占比 "+value(stats.busy_percent,"%"),
      "累计空档 "+value(stats.idle_seconds," 秒"),
      "最长空档 "+value(stats.longest_gap_seconds," 秒"),
      "时间窗 "+value(stats.window_seconds," 秒")].join(" · ");
  }
  breakdown("modelHistory",[history("本库全部",data.timing),history("本模型",limit.timing)]);
}
const modes=["runs","plan","changes","inbox"];
const issues=data.inbox||[];
let mode="runs", current="", state="all";
const keyOf=g=>mode==="plan"||mode==="inbox"?g.id:g.name;
function switchTo(m,id=""){
  mode=m;current=id;state="all";
  $("query").value="";
  const choices=m==="inbox"?[["open","未解决"],["head","当前版本"],["platform","缺少环境"],["decision","产品决策"],["review","待复核"],["history","有后续批次"],["all","全部记录"]]:
    m==="plan"?[["all","全部状态"],["ready","可推进"],["dependencies","等待依赖"],["environment","等待环境"]]:
    m==="runs"?[["all","全部批次"],["active","进行中或待推进"],["priority","待处理"],["done","已执行"],["past","有后续批次"]]:[["all","全部本地提交"]];
  $("filter").replaceChildren(...choices.map(([k,t])=>{const opt=make("option","",t);opt.value=k;return opt}));
  for(const k of modes)$(k).setAttribute("aria-pressed",String(m===k));
  render();$("list").scrollTop=0;
}
function source(){
  const q=$("query").value.trim().toLowerCase(),f=$("filter").value;
  if(mode==="inbox")return issues.filter(i=>{
    if(f==="open"&&i.stage==="history"||f==="head"&&(!i.current||i.stage==="history"))return false;
    if(!["open","head","all"].includes(f)&&i.stage!==f)return false;
    return [i.id,i.title,i.revision,i.summary,i.follow,...i.keys,...i.blocked].join(" ").toLowerCase().includes(q);
  });
  return (mode==="plan"?data.catalog:mode==="changes"?captures:groups).filter(g=>{
    const kind=mode==="plan"?g.ready:g.stage;
    if(f==="priority"&&(g.follow||!["review","incomplete","failed","blocked"].includes(kind)))return false;
    if(f==="past"&&!g.follow)return false;
    if(!["all","priority","past"].includes(f)&&kind!==f)return false;
    if(!q)return true;
    const text=mode==="plan"?[g.id,g.scope,g.title,g.next,g.acceptance,g.platforms]:[g.name,g.title,g.revision,g.outcome.commit,...g.nodes.flatMap(n=>[n.topic,n.id,n.goal,n.scope,n.role])];
    return text.join(" ").toLowerCase().includes(q);
  });
}
function render(){
  const items=source(), target=$("list"), detail=$("detail");
  target.replaceChildren();detail.replaceChildren();
  if(mode==="runs"&&!groups.length&&data.ordinary_summary){
    target.append(make("p","empty","本库暂无具名批次"));
    detail.append(make("p","empty","本库普通任务的收回与等候情况见上方汇总。"));
    return;
  }
  if(!items.length){target.append(make("p","empty","没有匹配项"));detail.append(make("p","empty","试试其他编号或筛选条件"));return}
  if(!items.some(i=>keyOf(i)===current)){current=keyOf(items[0]);state="all"}
  for(const g of items){
    const key=keyOf(g);
    const btn=button("entry",undefined,()=>{
      const scroll=target.scrollTop;
      current=key;state="all";render();target.scrollTop=scroll;
      target.querySelector('[aria-current="true"]').focus({preventScroll:true});
    });
    btn.setAttribute("aria-current",String(current===key));
    if(mode==="inbox"){
      btn.append(row(make("code","",g.batch||"调度器"),badge(g.stage,g.label)),make("strong","",g.title),
        make("small","",[(g.revision||"").slice(0,10),g.current?"当前版本":g.revision?"历史版本":"",g.blocked.length?"影响 "+g.blocked.length+" 个批次":""].filter(Boolean).join(" · ")));
      target.append(btn);continue;
    }
    const status = mode === "plan" ? badge(g.ready, g.ready === "ready" ? "可推进" : null) : batchBadge(g);
    btn.append(row(make("code","",key),status),make("strong","",g.title));
    if(mode==="plan"){
      btn.append(make("small","","风险 "+g.risk+" · 可解除 "+g.unlocks.length+" · 下游 "+g.downstream));
    }else{
      const peak=g.lease_peak==null?"":" · 租约峰值 "+g.lease_peak;
      btn.append(row(make("small","mono",(g.outcome.commit||g.revision).slice(0,10)),make("small","",(g.counts.done||0)+" / "+g.nodes.length+" 节点"+peak)),progress(g));
    }
    target.append(btn);
  }
  const picked=items.find(i=>keyOf(i)===current);
  if(mode==="plan")describe(picked,detail);else if(mode==="inbox")issue(picked,detail);else tasks(picked,detail);
}
function issue(item,box){
  box.append(row(make("h2","",item.title),badge(item.stage,item.label)),make("div","meta",item.revision||"共享调度状态"),make("div","summary",item.summary));
  const list=make("dl");
  for(const [k,values] of [["关联项",item.keys],["等待此项",item.blocked],["来源批次",[item.batch]],["后续批次",[item.follow]]]){
    if(!values.some(Boolean))continue;
    const value=make("dd");
    for(const term of values){
      const view=byName.has(term)?"runs":data.catalog.some(t=>t.id===term)?"plan":null;
      value.append(view?button("link",term,()=>switchTo(view,term)):make("code","",term),"　");
    }
    list.append(make("dt","",k),value);
  }
  box.append(list);
}
function describe(t,box){
  box.append(row(make("h2","",t.title),badge(t.ready,t.status)),make("div","meta",t.id+" · "+t.scope+" · "+t.priority));
  box.append(make("div","summary",t.next));
  const dl=make("dl");
  for(const [k,v] of [["范围",t.contract],["验收",t.acceptance],["平台",t.platforms],["风险",t.risk+" / 5"],["关键路径",t.critical+" 条后续依赖边"],["全部下游",t.downstream],["尚缺前置",t.blocked_by],["可直接解除",t.unlocks]]){
    const x=make("dd");
    if(Array.isArray(v)&&v.length){
      for(const dep of v){x.append(button("link",dep,()=>{switchTo("plan",dep);$("list").querySelector('[aria-current="true"]').scrollIntoView({block:"nearest"})}),"　")}
    }else x.textContent=Array.isArray(v)?"无":String(v);
    dl.append(make("dt","",k),x);
  }
  box.append(dl);
}
function describeBatch(g){
  const m=g.outcome, results=[];
  if(m.counts){
    results.push(Object.entries(m.counts).map(([k,v])=>(names[k]||k)+" "+v).join("　"));
    if(m.verifications!==undefined)results.push("有效检查计数 "+m.verifications+"，自动补验 "+m.recovered+" 组");
    if(m.skipped?.length)results.push("待补验 "+m.skipped.join("、"));
    if(m.failed?.length)results.push("待检查 "+m.failed.join("、"));
    if(m.controls)results.push("已运行 "+m.controls+" 个原始对照，未识别的变化需要结合契约核对");
  }
  if(m.commit)results.push("本地提交 "+m.commit+"，当时架构待审 "+m.pending+" 项");
  if(g.review_changes)results.push("有 "+g.review_changes+" 个分片提出修改建议，须逐项核实");
  if(g.follow)results.push("首轮记录保留，后续结果按各自的候选版本归属");
  if(!results.length)results.push(Object.entries(g.counts).map(([k,v])=>(names[k]||k)+" "+v).join("　"));
  if(g.lease_peak!=null)results.unshift("本批次租约峰值 "+g.lease_peak);
  return results.join("。");
}
/** @type {Readonly<Record<string, string>>} */
/** @type {Readonly<Record<string, string>>} */
const admissionReasons={claimed:"已领取",capacity:"等待全局容量",model_capacity:"等待模型容量",quota:"等待额度",provider:"等待模型通道",dependency:"等待依赖",writer:"等待独占写入",cooldown:"等待冷却结束",width:"等待调度宽度名额",priority:"等待优先任务"};
/** @type {Readonly<Record<string, string>>} */
/** @type {Readonly<Record<string, string>>} */
const admissionVotes={fixed:"固定",peer:"其他前台",unknown:"未知",pressure_cpu:"CPU 压力",pressure_memory:"内存压力",pressure_process:"进程压力",provider:"模型通道",hold:"维持",idle:"空闲",missing:"缺少数据",grow:"增加",sampling:"采样中",resume:"恢复"};
function tasks(g,box){
  box.append(row(make("h2","",g.title),batchBadge(g)),make("div","meta",g.name+" · "+g.revision));
  const note=make("div","summary",describeBatch(g));
  if(g.follow)note.append("　",button("link","查看 "+g.follow,()=>switchTo("runs",g.follow)));
  box.append(note);
  const tabs=make("div","cells");
  for(const [k,v] of [["all",g.nodes.length],...Object.entries(g.counts)]){
    const b=button("cell",(names[k]||"全部")+" "+v,()=>{state=k;box.replaceChildren();tasks(g,box)});
    b.setAttribute("aria-pressed",String(k===state));tabs.append(b);
  }
  box.append(tabs);
  const list=make("div","listing"),head=make("div","task heading");
  for(const t of ["任务与范围","执行","尝试","验收或意见"])head.append(make("span","",t));
  list.append(head);
  /** @type {Readonly<Record<string, number>>} */
  const weight={running:0,blocked:1,expired:1,unconfirmed:1,ready:2,waiting:3,done:4,stale:5};
  const needle=$("query").value.toLowerCase().trim();
  const match=n=>[n.id,n.goal,n.role,n.topic,n.scope].join(" ").toLowerCase().includes(needle);
  let filtered=g.nodes.filter(n=>state==="all"||n.state===state);
  if(needle&&filtered.some(match))filtered=filtered.filter(match);
  filtered.sort((a,b)=>weight[a.state]-weight[b.state]||b.risk-a.risk||b.unlocks-a.unlocks);
  for(const n of filtered){
    const more=make("div","extra");more.hidden=true;
    const entry=button("task",undefined,()=>{more.hidden=!more.hidden;entry.setAttribute("aria-expanded",String(!more.hidden))});
    entry.setAttribute("aria-expanded","false");
    const first=make("div",""), key=n.id.slice(g.name.length+1);
    first.append(make("strong","",key),make("span","sub",n.role+" · 风险 "+n.risk+" · 可解除 "+n.unlocks));
    const admission=n.admission;
    if(admission){
      const result=admissionReasons[admission.reason];
      const vote=admissionVotes[admission.vote];
      if(result && vote){
        first.append(make("span","sub",`最近调度记录 · 第 ${admission.attempt} 次 · ${result}`));
        const observed=new Date(admission.at*1000).toLocaleString("zh-CN",{hour12:false});
        for(const [label,text] of [
          ["调度观测",`${observed} · 第 ${admission.attempt} 次 · ${result}`],
          ["当时容量",`派工后租约 ${admission.active} / 目标 ${admission.target} · 模型租约 ${admission.models} / 上限 ${admission.model_cap}`],
          ["本前台投票",`${vote}（仅供参考）`],
          ["历次等待",Array.from(new Set((n.admission_history||[])
            .filter((/** @type {{reason:string}} */ item)=>item.reason!=="claimed")
            .map((/** @type {{reason:string,vote:string}} */ item)=>admissionReasons[item.reason]+" · "+admissionVotes[item.vote]))).join("、")||"无记录"]
        ]){
          const line=make("p","");
          line.append(make("small","",label+"　"),document.createTextNode(String(text)));
          more.append(line);
        }
      }
    }
    const value=n.verdict||n.decision;
    entry.append(first,badge(n.state),make("code","",n.attempt+"/"+n.attempts),value?badge(value):make("span","sub","—"));
    const values=[["任务",n.goal||n.topic],["范围",n.scope],["执行环境",n.platform],["待补条件",n.requires||n.reason],["等待节点",n.wait],["前置与子项",n.after],["独占资源",n.resources],["本地提交",n.commit],["证据索引",n.proofs]];
    for(const [k,v] of values){
      if(!v||v.length===0)continue;
      const ln=make("p","");ln.append(make("small","",k+"　"),document.createTextNode(Array.isArray(v)?v.join("、"):v));more.append(ln);
    }
    more.append(make("code","","./hive flow show "+n.id));list.append(entry,more);
  }
  box.append(list);
}
for(const tab of modes)$(tab).onclick=()=>switchTo(tab);
$("reset").onclick=()=>switchTo(mode);
$("filter").onchange=()=>{state="all";render()};
$("query").oninput=()=>{state="all";render()};
init();switchTo("runs");

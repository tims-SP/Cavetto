"""Bounded review slices. Only the dispatcher can map a response to the original full rule."""
import json
from graph import Halt,identity
from agents import Invalid,valid_review
from swarm import ruling_template

def sections(items,size=5):
    if type(size)!=int or size<1 or size>8:raise ValueError('invalid section limit')
    if len(set(items))!=len(items) or any(not isinstance(k,str) or not k.strip() for k in items):raise Halt('invalid findings')
    return [{f'R{j+1:03d}':items[j] for j in range(i,min(i+size,len(items)))} for i in range(0,len(items),size)] or [{}]

def ask_for(prompt,items,table):
    if not items and not table:return prompt
    if not table or any(k!=f'R{items.index(v)+1:03d}' for k,v in table.items()):raise Halt('unknown mapping')
    template=ruling_template(items)
    if prompt.count(template)!=1:raise Halt('missing or ambiguous instructions')
    scope='逐项核对本片完整变更。仅对以下编号的审查项分别写出结论和具体理由，每条建议在 90 字内，不可省略。保留全部编号，不抄长键。若别处有实际阻塞，仍须记录在 blocking。编号与原项映射如下。\n'
    scope+=json.dumps(table,ensure_ascii=False,sort_keys=True)
    scope+='\n除上述字段，必须输出 rulings 对象。逐项填写独立的非空字符串。格式如下。\n'
    scope+=json.dumps({'rulings':dict.fromkeys(table,'结论和理由')},ensure_ascii=False)
    return prompt.replace(template,scope)

def expand(obj,table):
    if not valid_review(obj,tuple(table)):raise Invalid('missing or extra ruling ID')
    mapped={item:obj['rulings'][code] for code,item in table.items()}
    if len(mapped)!=len(table):raise Invalid('ambiguous finding ID')
    return dict(obj,rulings=mapped)

def merge(items,units):
    if not units:raise Invalid('no reviews')
    notes=[];limits=[];reasons=[];rulings={}
    for table,obj in units:
        if any(item not in items or k!=f'R{items.index(item)+1:03d}' for k,item in table.items()):raise Invalid('mapping drift')
        if set(rulings).intersection(table.values()) or (not table and (items or len(units)!=1)):raise Invalid('overlap')
        result=expand(obj,table)
        notes.extend(result['blocking']);reasons.append(result['reason']);limits.extend(result['limits'])
        rulings.update(result['rulings'])
    merged=dict(verdict='repair' if notes else 'pass',blocking=notes,reason='\n'.join(reasons),
                limits=sorted(set(limits)),rulings=rulings)
    if len(items)!=len(set(items)) or not valid_review(merged,items):raise Invalid('incomplete merged review')
    return merged

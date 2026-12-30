"""Only locally authored recipes can turn a successful review into a local commit."""
from dataclasses import dataclass
from pathlib import Path
import json
from graph import Halt, I, identity, label
from agents import git,N
from ledger import snapshot
from delivery import Delivery,verify,verify_all
from platform_choice import linux_needed

@dataclass(frozen=True)
class Recipe:
    source:object
    follow:tuple
    helpers:tuple=()
    origin:str=''
    bound:tuple=()

    @property
    def revision(self):
        return self.bound[0] if self.bound else self.source.REV

    def fingerprint(self):
        import delivery,workshop
        setup=[]
        if getattr(self.source,'AUTO_PREPARE',False):
            import delivery_setup,certify,checkout_cache,handoff_chain
            setup=[delivery_setup,certify,checkout_cache,handoff_chain]
        return identity([self.follow,self.source.REV,self.source.PATHS,self.source.CHECKS,
            *([['bound',self.bound]] if self.bound else []),
            *([['origin',label(self.origin)]] if self.origin else []),
            *[(m if isinstance(m,Path) else Path(m.__file__)).read_text() for m in (self.source,delivery,workshop,*self.helpers,*setup)]])

def registered():
    import save_routes_recipe,save_routes
    import feed_stream_recipe,feed_stream,feed_stream_checks,feed_text
    import sdk_init_recipe,sdk_init_lab,sdk_init_change
    import registration_retry,release_tail
    import registration_recipe,registration_change,registration_checks,registration_lab
    import reader_session_recipe,reader_session,reader_checks,desktop_pending,additions
    import project_recipe,project_lab,project_host
    import attachment_recipe,attachment_lab,attachment_window,assessment_gate
    import receipt_recipe,receipt_conflict
    import intent_recipe,intent_lab,intent_change,intent_ownership
    import blur_recipe,blur_probe
    import exports_recipe,exports_lab,exports_recheck
    import reading_recipe,reading_lab
    import response_lab,response_recipe
    import feed_markup,feed_blocks,feed_lab,feed
    import catalog_recipe,catalog_trial,catalog_linux,host_checks
    import palette_recipe,palette_trial,check_settings
    import books_recipe,books_trial,books_browser,books_lab
    import books_order
    import books_intent
    import preview_recipe,preview_assets,bridge_trial,bridge_live,preview_choice,preview_shared
    return {'save-routes-q1':Recipe(save_routes_recipe,('M1-SAVE','M1-RECOVERY','M1-DESKTOP'),
            (save_routes,host_checks,assessment_gate)),
            'feed-stream-q1':Recipe(feed_stream_recipe,('M4-SOURCE','M1-RECOVERY','M1-SAVE'),
            (feed_stream,feed_stream_checks,feed_text,host_checks,assessment_gate)),
            'sdk-init-q1':Recipe(sdk_init_recipe,('M3-SDK','M1-CI','M2-WORKER','M1-RUNE'),
            (sdk_init_lab,sdk_init_change,assessment_gate)),
            'registration-q1':Recipe(registration_recipe,('M1-SAVE','M1-RECOVERY','M1-DESKTOP'),
            (registration_change,registration_change.OWNER,registration_checks,registration_lab,additions,reader_session,host_checks,assessment_gate)),
            'registration-q2':Recipe(registration_retry,('M1-SAVE','M1-RECOVERY','M1-DESKTOP'),
            (registration_recipe,release_tail,registration_change,registration_change.OWNER,registration_checks,registration_lab,additions,reader_session,host_checks,assessment_gate)),
            'reader-session-q1':Recipe(reader_session_recipe,('M4-SOURCE','M1-RECOVERY','M1-INSTALL','M1-SAVE'),
            (reader_session,reader_checks,intent_lab,desktop_pending,additions,host_checks,assessment_gate)),
            'project-q1':Recipe(project_recipe,('M1-CI','M2-WORKER','M3-SDK','M1-RUNE'),
            (project_lab,project_host,host_checks,assessment_gate)),
            'attachment-q2':Recipe(attachment_recipe,('M3-PICKER','M1-BEHAVIOR','M1-SHELL','M1-REMOUNT'),
            (attachment_lab,attachment_window,check_settings,check_settings.DRIVER,host_checks,assessment_gate)),
            'receipt-q1':Recipe(receipt_recipe,('M1-SAVE','M1-RECOVERY','M1-INSTALL'),(host_checks,)),
            'receipt-q2':Recipe(receipt_conflict,('M1-SAVE','M1-RECOVERY','M1-INSTALL'),(receipt_recipe,host_checks)),
            'intent-q1':Recipe(intent_recipe,('M4-SOURCE','M1-RECOVERY','M1-SAVE','M1-INSTALL'),(intent_lab,intent_change,host_checks)),
            'intent-q2':Recipe(intent_ownership,('M4-SOURCE','M1-RECOVERY','M1-SAVE','M1-INSTALL'),(intent_recipe,intent_lab,intent_change,host_checks)),
            'intent-q3':Recipe(intent_ownership,('M4-SOURCE','M1-RECOVERY','M1-SAVE','M1-INSTALL'),(intent_recipe,intent_lab,intent_change,host_checks),'intent-q2'),
            'blur-q1':Recipe(blur_recipe,('M1-RUNE','M1-DISPLAY','M1-PAINT'),(blur_probe,)),
            'exports-q1':Recipe(exports_recipe,('M1-CI','M1-BEHAVIOR','M1-REMOUNT'),(exports_lab,)),
            'exports-q2':Recipe(exports_recheck,('M1-CI','M1-BEHAVIOR','M1-REMOUNT'),(exports_lab,exports_recipe),'exports-q1'),
            'response-q1':Recipe(response_recipe,('M4-SOURCE','M1-RECOVERY'),(response_lab,host_checks)),
            'reader-q1':Recipe(reading_recipe,('M4-SOURCE','M1-SAVE'),(reading_lab,)),
            'html-q1':Recipe(feed_markup,('M4-SOURCE','M1-SAVE','M4-MEDIA'),(feed_lab,feed)),
            'html-q2':Recipe(feed_blocks,('M4-SOURCE','M1-SAVE','M4-MEDIA'),(feed_markup,feed_lab,feed)),
            'catalog-q1':Recipe(catalog_recipe,('M1-DESKTOP','M1-INSTALL','M1-RECOVERY','M5-SIGN'),(catalog_trial,catalog_linux,host_checks)),
            'palette-q1':Recipe(palette_recipe,('M1-BEHAVIOR','M1-REMOUNT','M1-SHELL','M4-APPS'),(palette_trial,check_settings,host_checks)),
            'books-q1':Recipe(books_recipe,('M4-MEDIA','M4-APPS','M1-SAVE'),(books_trial,books_browser,books_lab,host_checks)),
            'books-q2':Recipe(books_order,('M4-MEDIA','M4-APPS','M1-SAVE'),(books_recipe,books_trial,books_browser,books_lab,host_checks)),
            'books-q3':Recipe(books_intent,('M4-MEDIA','M4-APPS','M1-SAVE'),(books_order,books_recipe,books_trial,books_browser,books_lab,host_checks)),
            'preview-q1':Recipe(preview_recipe,('M1-CI','M2-BOOT','M2-WORKER','M1-DESKTOP'),(preview_assets,bridge_trial,bridge_live,bridge_live.DRIVER,host_checks)),
            'preview-q2':Recipe(preview_choice,('M1-CI','M2-BOOT','M2-WORKER','M1-DESKTOP'),(preview_recipe,preview_assets,bridge_trial,bridge_live,bridge_live.DRIVER,host_checks)),
            'preview-q3':Recipe(preview_shared,('M1-CI','M2-BOOT','M2-WORKER','M1-DESKTOP'),(preview_choice,preview_recipe,preview_assets,bridge_trial,bridge_live,bridge_live.DRIVER,host_checks))}

def plan(name,after=()):
    from station import Plan
    from handoff_chain import bind
    entry=registered().get(label(name))
    if not entry:raise Halt('unknown delivery')
    entry=bind(name,entry,after)
    return Plan(name,entry.revision,'delivery',after=after,contract=entry.fingerprint())

def resolve(p):
    from handoff_chain import bind
    from station import Plan
    entry=bind(p.name,registered()[p.name],p.after)
    if Plan(p.name,entry.revision,'delivery',after=p.after,contract=entry.fingerprint()).record()!=p.record():
        raise Halt('recipe changed since registration')
    return entry

def recheckable(states,checks,review):
    fields={'brief','develop','candidate','audit','review','handoff',*checks}
    if (set(states)!=fields or any(states[k]!='done' for k in ('brief','develop','candidate'))
        or states['handoff']!='blocked' or states['review']!='blocked'
        or any(s not in ('blocked','done') for s in states.values())):
        return False
    if any(states[k]=='blocked' for k in checks):return True
    # Only the local, pre-dispatch size guard permits repeating a green candidate.
    return states['audit']=='done' and review=={'stop':'oversize context'}

def build(p):
    entry=resolve(p)
    if getattr(entry.source,'AUTO_PREPARE',False) and not entry.origin:
        from delivery_setup import prepare
        prepare(p,entry)
    ctor=Delivery
    if hasattr(entry.source,'CREATES'):
        from additions import ModuleDelivery
        ctor=ModuleDelivery
    if not (I/'plans'/(p.name+'-worker')/'audit').is_file():raise Halt('no checked workspace')
    if entry.origin:
        original=registered()[entry.origin]
        if (entry.origin==p.name or original.origin or original.source.REV!=p.revision or original.follow!=entry.follow
            or getattr(original.source,'CREATES',())!=getattr(entry.source,'CREATES',())
            or original.source.PATHS!=entry.source.PATHS or set(entry.source.CHECKS)!=set(original.source.CHECKS)):
            raise Halt('recheck scope changed')
        from station import Registry
        parent=Registry().load(entry.origin)
        if resolve(parent)!=original or set(p.after)!=set(parent.after):raise Halt('unexpected recheck source')
        with snapshot() as c:
            states=dict(c.execute("""SELECT j.role,j.state FROM flow_node n JOIN job j USING(id)
                             JOIN flow_run r ON r.name=n.run WHERE n.run=? AND r.state='open'""",(parent.name,)))
            result=c.execute("SELECT result FROM job WHERE id=?",(parent.name+':review',)).fetchone()
        if not recheckable(states,original.source.CHECKS,json.loads(result[0]) if result and result[0] else None):
            raise Halt('unsafe recheck state')
    return ctor(entry.source,p.name,p.revision,base=p.base,local=True,stage=entry.origin or None,origin=entry.origin or None).flow

def successor(p,handoff,entry):
    from station import Plan
    revision=handoff.get('local')
    if not revision or handoff.get('merge') is not False:raise Halt('expected a local handoff')
    # Never infer a candidate from a moving HEAD.
    report=json.loads(verify(handoff['summary']).read_text())
    if (report['local_commit'],report['revision'],report['base'],report['merge'])!=(revision,p.revision,p.base,False):
        raise Halt('handoff provenance mismatch')
    verify_all(report)
    raw=verify(report['results']['candidate']['candidate']).read_bytes()
    import subprocess as sp
    if git(N,'rev-parse',revision+'^')!=p.revision or raw!=sp.check_output(
        ['git','diff','--no-ext-diff','--no-textconv','--binary',p.revision,revision],cwd=N):
        raise Halt('unexpected delivery contents')
    return Plan(p.name+'-verify',revision,topics=entry.follow,after=(p.name,),base=p.base,linux=linux_needed(entry.follow))

def followups(registry,names,*,discover=False,checked=None,errors=None):
    from station import declare,DB
    import subprocess
    if registry.db!=DB:return []
    if checked is None:checked=set()
    with snapshot(registry.db) as c:
        rows=c.execute("""SELECT p.name,j.result,v.spec,v.stamp,r.state,
            (EXISTS(SELECT 1 FROM flow_node a WHERE a.run=v.name) AND
             NOT EXISTS(SELECT 1 FROM flow_node b JOIN job k USING(id) WHERE b.run=v.name AND k.state!='done'))
            FROM flow_plan p JOIN flow_run f USING(name)
            JOIN flow_node n ON n.run=f.name JOIN job j USING(id)
            LEFT JOIN flow_plan v ON v.name=p.name||'-verify'
            LEFT JOIN flow_run r ON r.name=v.name
            WHERE f.state='open' AND j.role='handoff' AND j.state='done'""").fetchall()
    out=[]
    for name,result,spec,stamp,state,closed in rows:
        if discover and name not in names and closed:continue
        if name in checked or (not discover and name not in names) or name not in registered():continue
        checked.add(name)
        try:
            parent=registry.load(name)
            if parent.mode!='delivery':continue
            entry=resolve(parent)
            p=successor(parent,json.loads(result),entry)
            if spec is None:declare(p)
            else:
                if p.record()!=spec or stamp!=identity(spec):raise Halt('unexpected follow-up scope')
                registry.load(p.name)
            if state in (None,'open') and (not discover or name in names):out.append(p.name)
            if state not in (None,'open') and name in names:raise Halt('verification '+state)
        except (Halt,KeyError,ValueError,OSError,subprocess.SubprocessError) as exc:
            if errors is None:raise
            errors[name+'-verify']=type(exc).__name__
    return out

"""Reuse the two existing parsers and verify their normalized output against pinned observations."""
from delivery import proof,verify,replace,Halt,Invalid,I,updated,regular
from agents import git,digest,save
from pathlib import Path
import feed, feed_lab as lab, json,subprocess as sp,sys,os,re
from ledger import snapshot

REV='da38ef8f1a431c3840844f469716630847e6bfe9'
TARGET=lab.PATH
PATHS=[TARGET]
GOAL='本地和订阅源的 HTML、XHTML 与 RSS 文字保留行内词与标点，真实块之间保留分隔，忽略脚本、样式和模板内容。'
CONTRACT='FTR-ECO-002，CMP-HOST-FEEDS。只改宿主纯文本投影及本模块测试。保留 HTML 与 XML 原有解析库及输入预算，使用无递归遍历。不获取外链。保留文本字段优先级、显式 GUID/链接和原来的缺省身份规则。内容改变时无显式标识的内容摘要会随之改变，不代替旧文章。'
CHECKS={'mac':('cargo:mac',),'linux':('docker:next',),'compare':('cargo:mac',)}
MSG='fix(feeds): 让 HTML 与 XHTML 共用行内文字和段落边界规则'
TESTS=['markup_keeps_words_and_skips_inert_content','markup_separates_semantic_blocks_in_both_feed_inputs','markup_respects_literal_text_and_identity','markup_titles_count_visible_characters']
FIXTURE=r'''    #[test]
    fn markup_keeps_words_and_skips_inert_content() {
        let atom = br#"<feed xmlns="http://www.w3.org/2005/Atom">
          <title type="html">Ca&lt;b&gt;fe&lt;/b&gt; &amp;amp; Tea</title>
          <entry><id>fixed</id><title type="html">Te&lt;i&gt;a&lt;/i&gt;!</title>
            <content type="html">&lt;p&gt;Te&lt;b&gt;a&lt;/b&gt;!&lt;/p&gt;&lt;p&gt;A&lt;script&gt;x&lt;/script&gt;B&lt;/p&gt;</content>
          </entry></feed>"#;
        let rss = br#"<rss><channel><title>Feed</title><item>
          <guid>fixed</guid><description><![CDATA[<p>Te<em>a</em>!</p><p>A<style>bad</style><template>X</template>B</p>]]></description>
          </item></channel></rss>"#;
        for body in [atom.as_slice(), rss.as_slice()] {
            for feed in [read_local_feed(body), parse_foundation("snapshot", body)] {
                let feed = feed.unwrap();
                assert_eq!(feed.stories[0].id, "fixed");
                assert_eq!(feed.stories[0].text, "Tea! AB");
                if body == atom {
                    assert_eq!(feed.title, "Cafe & Tea");
                    assert_eq!(feed.stories[0].title, "Tea!");
                }
            }
        }
    }

    #[test]
    fn markup_separates_semantic_blocks_in_both_feed_inputs() {
        let xml = r#"<feed xmlns="http://www.w3.org/2005/Atom"><title>News</title>
          <entry><id>1</id><content type="xhtml"><div xmlns="http://www.w3.org/1999/xhtml">
            <header>茶<b>园</b></header><article>Next<aside>Side</aside>End</article><footer>By</footer><address>West</address>
            <dl><dt>Time</dt><dd>10am</dd></dl><figure><figcaption>Green</figcaption>Hill</figure><pre>One<hr/>Two</pre>
          </div></content></entry></feed>"#;
        for feed in [read_local_feed(xml.as_bytes()), parse_foundation("news", xml.as_bytes())] {
            assert_eq!(
                feed.unwrap().stories[0].text,
                "茶园 Next Side End By West Time 10am Green Hill One Two"
            );
        }
    }

    #[test]
    fn markup_respects_literal_text_and_identity() {
        let data = r#"{"version":"https://jsonfeed.org/version/1.1","title":"Tea","items":[
            {"id":"tea","content_html":"<b>茶</b>叶 &amp; Te<i>a</i>!<br>Next"},
            {"url":"https://example.org/a","content_text":"<b>literal</b>","content_html":"ignored"}]}"#;
        let feed = parse_foundation("news", data.as_bytes()).unwrap();
        assert_eq!(feed.stories[0].id, "tea");
        assert_eq!(feed.stories[0].text, "茶叶 & Tea! Next");
        assert_eq!(feed.stories[1].id, "https://example.org/a");
        assert_eq!(feed.stories[1].text, "<b>literal</b>");
        assert!(read_local_feed(data.as_bytes()).is_err());
        let xml = br#"<feed><entry><id>one</id>
            <content type="html">&lt;script&gt;bad&lt;/script&gt;</content>
            <summary type="text">&lt;b&gt;literal&lt;/b&gt;</summary></entry></feed>"#;
        assert_eq!(read_local_feed(xml).unwrap().stories[0].text, "<b>literal</b>");
    }

    #[test]
    fn markup_titles_count_visible_characters() {
        for count in [1023, 1024] {
            let title = format!("{}&lt;em&gt;园&lt;/em&gt;", "茶".repeat(count));
            let xml = format!("<feed><entry><title type='html'>{title}</title><content>x</content></entry></feed>");
            let result = read_local_feed(xml.as_bytes());
            if count == 1023 {
                assert_eq!(result.unwrap().stories[0].title.chars().count(), 1024);
            } else {
                assert!(result.is_err());
            }
        }
    }

'''
def regression(source):
    anchor='    #[test]\n    fn '+feed.TEST
    return replace(source,anchor,FIXTURE+anchor)

def trial(which):
    stage=I/'verified/html-q1'
    if git(stage,'status','--porcelain') or git(stage,'rev-parse','HEAD')!=REV:raise Halt('invalid test tree')
    old=regular(stage/TARGET,stage)
    target=regression(old) if which=='red' else transform({TARGET:old},CHOICE)[TARGET]
    logfile=I/'logs'/('flow-html-'+which+'.log')
    try:
        updated(stage/TARGET,target)
        with logfile.open('xb') as log:
            cmd=['cargo','test','--locked','--offline','-p','cavetto-host-feeds','--lib']
            if which=='red':cmd+=['markup_']
            code=sp.run(cmd,cwd=stage,stdout=log,stderr=sp.STDOUT,timeout=440).returncode
        if which=='red':
            if code!=101:raise Halt('expected initial regression failures')
            print(baseline(None)['summary'])
        else:
            if code or not all(name+' ... ok' in logfile.read_text() for name in TESTS):raise Halt('trial failed')
            print('passed')
    finally:
        if regular(stage/TARGET,stage)!=target:raise Halt('unexpected test edit')
        updated(stage/TARGET,old)

def baseline(flow):
    p=I/'logs/flow-html-red.log'
    if not all(name+' ... FAILED' in p.read_text() for name in TESTS):raise Halt('incomplete reproduction')
    return dict(summary='四个公开接口测试均在原版失败，包括标题达到上限、语义块、保留连续文本与 HTML 中排除不可读内容。另有 25 个实测对照组。',evidence=proof(p),fixture=digest(FIXTURE.encode()))

PROJECTION=r'''enum Markup<'a> {
    Text(&'a str),
    Element(&'a str),
    Ignore,
}

// Walk either parser's existing tree without recursion. Inline markup does not
// insert whitespace, while entering and leaving a block separates adjacent runs.
fn project_text<'a, N: Copy, C: DoubleEndedIterator<Item = N>>(
    root: N,
    describe: impl Fn(N) -> Markup<'a>,
    children: impl Fn(N) -> C,
) -> String {
    let mut text = String::new();
    let mut stack = vec![Some(root)];
    while let Some(entry) = stack.pop() {
        let Some(node) = entry else {
            text.push(' ');
            continue;
        };
        match describe(node) {
            Markup::Text(value) => text.push_str(value),
            Markup::Ignore | Markup::Element("script" | "style" | "template") => {}
            Markup::Element(name) => {
                if matches!(
                    name,
                    "address" | "article" | "aside" | "blockquote" | "br" | "caption" | "dd"
                        | "div" | "dl" | "dt" | "figcaption" | "figure" | "footer" | "h1" | "h2"
                        | "h3" | "h4" | "h5" | "h6" | "header" | "hr" | "li" | "main" | "nav"
                        | "ol" | "p" | "pre" | "section" | "table" | "td" | "th" | "tr" | "ul"
                ) {
                    text.push(' ');
                    stack.push(None);
                }
                stack.extend(children(node).rev().map(Some));
            }
        }
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn plain(input: &str) -> String {
    let html = scraper::Html::parse_fragment(input);
    project_text(
        *html.root_element(),
        |node| match node.value() {
            scraper::Node::Text(value) => Markup::Text(value),
            scraper::Node::Element(element) => Markup::Element(element.name()),
            _ => Markup::Ignore,
        },
        |node| node.children(),
    )
}

fn rich_text(root: Node<'_, '_>) -> String {
    project_text(
        root,
        |node| match node.node_type() {
            roxmltree::NodeType::Text => Markup::Text(node.text().unwrap_or_default()),
            roxmltree::NodeType::Element => Markup::Element(node.tag_name().name()),
            _ => Markup::Ignore,
        },
        |node| node.children(),
    )
}

'''
CHOICE=dict(collector='shared',inline='continuous',boundaries='block',inert='skip',reject=False)

def transform(original,decision):
    if any(decision.get(k)!=v for k,v in CHOICE.items()) or decision.get('reject') is not False:raise Invalid('unresolved markup decision')
    old=original[TARGET]
    left,right=old.index('fn plain('),old.index('fn xml_title(')
    if right<=left or old[left:right].count('fn ')!=2:raise Halt('different source')
    return {TARGET:regression(old[:left]+PROJECTION+old[right:])}

def context(flow):
    return '\n'.join(flow.source(TARGET,*v) for v in ((350,399),(424,444),(488,531),(579,605)))

def proposal(flow,prior):
    return prior['summary']+'\n'+context(flow)+'''
有空白才折叠，视觉块前后分开。输入例 Te<em>a</em>! 与 <p>A<style>bad</style><template>X</template>B</p>。选择方案并说明理由。返回 {"collector":"shared 或 separate","inline":"continuous 或 split","boundaries":"block 或 all","inert":"skip 或 include","reject":false,"reason":"判断与测试依据"}。不可行才选 reject=true。'''


def replay(flow,ctx):
    with snapshot() as conn:
        old={k:json.loads(row[0]) for k in lab.CASES for row in conn.execute(
            "SELECT result FROM job WHERE id=? AND state='done'",('feed-lab-f701:observe-'+k,))}
        seeds={k:json.loads(row[0]) for k in lab.CASES for row in conn.execute(
            "SELECT result FROM job WHERE id=? AND state='done'",('feed-lab-f701:sample-'+k,))}
    if set(old)!=set(lab.CASES) or set(seeds)!=set(old):raise Halt('missing observations')
    if sp.check_output(['git','show',lab.REV+':'+TARGET],cwd=flow.stage)!=flow.original[TARGET].encode():raise Halt('baseline drift')
    tmp=flow.folder/ctx.token
    (tmp/'src').mkdir(parents=True)
    (tmp/'Cargo.toml').write_text('[package]\nname="cavetto-markup-comparison"\nversion="0.1.0"\nedition="2021"\n[dependencies]\ncavetto-host-feeds={path='+json.dumps(str(flow.stage/'crates/cavetto-host-feeds'))+'}\n')
    code=lab.RS.replace('let a=read_local_feed(xml.as_bytes()).unwrap();','''if xml.starts_with('{') {
        let a=parse_foundation("fixture",xml.as_bytes()).unwrap();
        println!("{}",a.stories[0].text);
        return;
    }
    let a=read_local_feed(xml.as_bytes()).unwrap();''')
    (tmp/'src/main.rs').write_text(code)
    (tmp/'Cargo.lock').write_bytes((flow.stage/'Cargo.lock').read_bytes())
    with (tmp/'build.log').open('xb') as log:
        proc=sp.run(['cargo','build','--offline','--message-format=json'],cwd=tmp,stdout=sp.PIPE,stderr=log,check=True,timeout=420)
    [product]=[obj['executable'] for line in proc.stdout.splitlines() if (obj:=json.loads(line)).get('executable') and obj['target']['name']=='cavetto-markup-comparison']
    binary=tmp/'compare'
    binary.write_bytes(Path(product).read_bytes())
    binary.chmod(0o700)
    trials={}
    n=0
    for k,data in old.items():
        origin=json.loads(verify(data['test']).read_text())
        fragment,expected=lab.render(k,lab.data(k,seeds[k]['example']))
        if (origin['case'],origin['fragment'],origin['expected'],origin['source'])!=(k,fragment,expected,lab.REV):raise Halt('case drift')
        observed={}
        for kind in ('html','xhtml','rss','json'):
            if kind=='json':
                body=json.dumps(dict(version='https://jsonfeed.org/version/1.1',items=[dict(id='stable',content_html=fragment)]))
                outputs=1
            else:
                body=lab.envelope(fragment,kind)
                outputs=2
            results=sp.check_output([binary],input=body,text=True,timeout=10).splitlines()
            observed[kind]=results
            if results!=[expected]*outputs:raise Halt('difference '+k+' '+kind)
            n+=outputs
        trials[k]=dict(before=data['test'],expected=expected,observed=observed)
    path=tmp/'results.json'
    save(path,dict(patch=ctx.inputs['candidate']['patch'],trials=trials))
    return dict(passed=n==175,summary=dict(replayed=150,json=25,cases=len(trials),mismatches=0),
                evidence=[proof(path),proof(tmp/'src/main.rs'),proof(tmp/'build.log')])

def check(flow,ctx):
    if ctx.name=='compare':return replay(flow,ctx)
    result=feed.check(flow,ctx)
    if not all(test+' ... ok' in verify(result['evidence'][0]).read_text() for test in TESTS):raise Halt('missing new assertions')
    result['summary']['regression']=TESTS
    return result

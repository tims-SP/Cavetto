"""Isolated regression and signed-off local release of the shared text boundary fix."""
from delivery import Delivery,proof,replace,Halt,Invalid,I,updated,regular
from agents import git,digest
from pathlib import Path
import sys,json,subprocess as sp,os,re,tempfile

REV='e951a99ca206f8cd5cf55378622b17343a095164'
TARGET='crates/cavetto-host-feeds/src/lib.rs'
PATHS=[TARGET]
GOAL='Reader 的本地与订阅源应把相邻 XHTML 表头按单元格区分，不把中文或英文单词中的行内排版断开。'
CONTRACT='FTR-ECO-002，CMP-HOST-FEEDS。只改共享纯文本投影与同模块回归。保留结构遍历、空白折叠、不执行或加载任何内容以及普通 HTML 解析路径。'
CHECKS={'mac':('cargo:mac',),'linux':('docker:next',)}
MSG='fix(feeds): 分隔相邻的 XHTML 表头并保留单元格内的连续文字'
TEST='xhtml_table_headers_keep_word_boundaries_in_both_feed_inputs'
FIXTURE='''    #[test]
    fn xhtml_table_headers_keep_word_boundaries_in_both_feed_inputs() {
        let xml = r#"<feed xmlns="http://www.w3.org/2005/Atom">
          <title>Tea</title><entry><id>prices</id><title>Market</title>
          <content type="xhtml"><div xmlns="http://www.w3.org/1999/xhtml"><table>
          <tr><th>茶<em>名</em></th><th>Pr<b>ice</b></th></tr>
          <tr><td>Sen<i>cha</i></td><td>10</td></tr></table></div></content>
          </entry></feed>"#;
        let local = read_local_feed(xml.as_bytes()).unwrap();
        let subscribed = parse_foundation("example", xml.as_bytes()).unwrap();
        let expected = "茶名 Price Sencha 10";
        assert_eq!(local.stories[0].text, expected);
        assert_eq!(subscribed.stories[0].text, expected);
    }

'''
def regression(source):
    pos='    #[test]\n    fn titles_preserve_inline_runs_across_local_and_subscribed_feeds()'
    return replace(source,pos,FIXTURE+pos)
def red():
    path=I/'verified/feed-q1'
    if git(path,'rev-parse','HEAD')!=REV or git(path,'status','--porcelain'):raise Halt('dirty experiment')
    old=regular(path/TARGET,path)
    new=regression(old)
    logfile=I/'logs/flow-feed-red.log'
    if logfile.exists():raise Halt('first failure already captured')
    try:
        updated(path/TARGET,new)
        with logfile.open('xb') as log:
            rc=sp.run(['cargo','test','--locked','-p','cavetto-host-feeds','--lib',TEST],cwd=path,stdout=log,stderr=sp.STDOUT,timeout=480).returncode
    finally:
        if regular(path/TARGET,path)!=new:raise Halt('unexpected change in private test')
        updated(path/TARGET,old)
    if rc!=101:raise Halt('expected a failing test')
    print(baseline(None))
def baseline(flow):
    path=I/'logs/flow-feed-red.log'
    text=path.read_text()
    if not all(item in text for item in (TEST+' ... FAILED','茶名Price Sencha 10','茶名 Price Sencha 10','1 failed;')):raise Halt('no proof of joined headings')
    return dict(summary='在原实现的共享解析器上加入两条公开入口的回归。读取本地内容得到 茶名Price Sencha 10，预期 茶名 Price Sencha 10。',red=proof(path),fixture=digest(FIXTURE.encode()))
def context(flow):
    return '\n'.join(flow.source(TARGET,*v) for v in ((350,395),(487,511),(620,648)))
def proposal(flow,prior):
    return prior['summary']+'\n'+context(flow)+'\n'+FIXTURE+"""
仅选择结构边界集合的最小修复。指出应增加的一个 XHTML 标签，如不可行给 reject=true。保留现有跳过和连续文本。返回 {"tag":"小写标签","inline":"preserve 或 split","reject":false,"reason":"覆盖两入口及不影响行内文字的理由"}。"""
def transform(original,decision):
    if decision.get('reject') is not False or decision.get('tag')!='th' or decision.get('inline')!='preserve':raise Invalid('unresolved text projection')
    return {TARGET:replace(regression(original[TARGET]),'| "blockquote" | "tr" | "td"','| "blockquote" | "tr" | "th" | "td"')}
def check(flow,ctx):
    cmd=['cargo','test','--locked','-p','cavetto-host-feeds','--lib']
    if ctx.name=='mac':
        rc,log=flow.execute(ctx,cmd,timeout=480)
    else:
        log=flow.folder/(ctx.token+'-linux.log')
        script='''set -euo pipefail
test "$(cat /tmp/next-revision)" = "$1"
tmp=$(mktemp -d /tmp/flow-feed.XXXXXXXX)
trap 'rm -rf "$tmp"' EXIT
cp -a Cargo.toml Cargo.lock apps crates core renderers tests shared schemas benchmarks assets platforms packages "$tmp"
cd "$tmp"
test "$(sha256sum crates/cavetto-host-feeds/src/lib.rs|cut -d' ' -f1)" = "$2"
cat >crates/cavetto-host-feeds/src/lib.rs
test "$(sha256sum crates/cavetto-host-feeds/src/lib.rs|cut -d' ' -f1)" = "$3"
mkdir tools
for p in /next/tools/*; do ln -s "$p" tools/; done
export CARGO_TARGET_DIR=/next/target CARGO_NET_OFFLINE=true
shift 3; "$@"'''
        data=(flow.stage/TARGET).read_bytes()
        with log.open('xb') as out:
            rc=sp.run([I/'run','dx','bash','-ec',script,'--',ctx.revision,digest(flow.original[TARGET].encode()),digest(data),*cmd],input=data,stdout=out,stderr=sp.STDOUT,timeout=650).returncode
    text=log.read_text()
    count=re.search(r'test result: ok\. (\d+) passed; 0 failed; 0 ignored;',text)
    if rc or not count or int(count[1])<5 or not all(n+' ... ok' in text for n in [TEST,'titles_preserve_inline_runs_across_local_and_subscribed_feeds']):raise Halt('feed verification '+log.name)
    return dict(passed=True,summary=dict(platform=ctx.name,tests=int(count[1]),regression=TEST),evidence=[proof(log)])
if __name__=='__main__':
    if sys.argv[1]=='red':red()
    else:
        import feed
        candidate=Delivery(feed,sys.argv[1],REV,stage='feed-q1',origin='feed-q1' if '--recheck' in sys.argv else None,local='--integrate-local' in sys.argv)
        results=candidate.flow.run()
        print(results)
        sys.exit(int(set(results.values())!={'done'}))

"""Run an external Rust application twice and compare full data, including identities and errors."""
import subprocess as sp,re,base64
from graph import I,Halt,label
from feed_stream import REV,L,PATHS,change
from host_checks import run
from agents import digest
PROGRAM=r'''use cavetto_host_feeds::{parse, parse_foundation, read_local_feed};
use std::hint::black_box;

fn main() {
    if std::env::args().nth(1).as_deref() == Some("long") {
        let text = "A ".repeat(875_000);
        let input = format!(r#"<feed><entry><id>ok</id><content type="xhtml"><div>{text}</div></content></entry></feed>"#);
        drop(text);
        let feed = black_box(read_local_feed(input.as_bytes())).unwrap();
        assert_eq!(feed.stories[0].text.len(), 1_749_999);
        return;
    }
    let words = ["abc"," tea ", "","链接", "😄", "\n\u{a0}", "中<i>文</i>", "x<em>y</em>z",
        "<p>A</p>B", "A<br/>B", "<div>a<b>b</b>c</div>", "<span>\t</span>",
        "A<!--break-->B", "<p> </p>", "<template>skip</template>", "<dl><dt>A</dt><dd>B</dd></dl>"];
    for a in words {
        for b in words {
            let body = format!("<div>{a}{b}</div>");
            let atom = format!(r#"<feed><title type="xhtml">{body}</title><entry><title type="xhtml">{body}</title><content type="xhtml">{body}</content></entry></feed>"#);
            let rss = format!("<rss><channel><item><description><![CDATA[{body}]]></description></item></channel></rss>");
            let nested = format!("<rss><channel><item><description>{body}</description></item></channel></rss>");
            for payload in [atom, rss, nested] {
                let raw = payload.as_bytes();
                let record = (read_local_feed(raw), parse_foundation("test", raw), parse("test",raw));
                println!("{}",serde_json::to_string(&record).unwrap());
            }
            let input = serde_json::json!({"version":"https://jsonfeed.org/version/1.1","items":[{"content_html":body}]}).to_string();
            let raw = input.as_bytes();
            println!("{}",serde_json::to_string(&(parse_foundation("test", raw),parse("test",raw))).unwrap());
        }
    }
}
'''
SCRIPT=r'''export CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=3
root=crates/cavetto-host-feeds
src=$root/src/lib.rs
example=$root/examples/flow_projection.rs
test ! -e "$example"
mkdir -p "$root/examples"
cat > "$example" <<'RUST_INPUT'
__CLIENT__
RUST_INPUT
cp "$src" new.rs
echo '__REFERENCE__' | base64 -d > reference.rs
echo '__REFERENCE_DIGEST__  reference.rs' | sha256sum --check
for variant in reference new; do
  cp "$variant.rs" "$src"
  cargo build --offline --locked -p cavetto-host-feeds --example flow_projection
  exe="$CARGO_TARGET_DIR/debug/examples/flow_projection"
  "$exe" >"$variant.actual"
  test "$(wc -l <"$variant.actual")" -eq 1024
  python3 - "$variant" "$exe" <<'RSS_SAMPLE'
import os,sys,time,statistics
peaks=[]
for i in range(3):
    pid=os.posix_spawn(sys.argv[2],[sys.argv[2],'long'],os.environ)
    tid,status,usage=os.wait4(pid,0)
    assert pid==tid and status==0
    peaks.append(usage.ru_maxrss)
print('SAMPLE',sys.argv[1],statistics.median(peaks),*peaks)
RSS_SAMPLE
done
cmp reference.actual new.actual
echo "IDENTICAL 1024 2816 $(sha256sum new.actual|cut -d' ' -f1)"
rm "$example"
cargo test --offline --locked -p cavetto-host-feeds --lib
node tools/build.mjs --all --profile=release
node tools/build.mjs --all --profile=debug
export CAVETTO_TEST_EDITOR_BOARD_DIST="$work/dist"
for test in reader-subscriptions reader-online-subscriptions;do
  npm_lifecycle_event=test:ts node tools/run-ts.mjs "tests/ts/run-$test.ts"
  echo "CHECKED $test"
done
export CAVETTO_TEST_ISOLATED_XVFB=1
xvfb-run -a -s "-screen 0 1440x960x24" dbus-run-session -- cargo test --offline --locked -p cavetto-foundation-host -p cavetto-dev-host --features cavetto-dev-host/bundled-desktop --lib -- feed:: resource_dialog::tests --include-ignored --test-threads=1
'''
def script(old):
    return (SCRIPT.replace('__REFERENCE__',base64.b64encode(old).decode())
        .replace('__REFERENCE_DIGEST__',digest(old)).replace('__CLIENT__',PROGRAM))

def inspect(log):
    text=log.read_text()
    peaks={k:int(v) for k,v in re.findall('(?m)^SAMPLE (reference|new) ([0-9]+) ',text)}
    counts=[int(n) for n in re.findall('test result: ok. ([0-9]+) passed; 0 failed; 0 ignored;',text)]
    if (set(peaks)!=set(('reference','new')) or 'IDENTICAL 1024 2816 ' not in text
        or sorted(counts)!=[1,17,30] or text.count('CHECKED reader-')!=2
        or 'bundled_desktop_requires_separate_site_and_read_gestures ... ok' not in text
        or 'native_feed_selection_does_not_require_provider_management_ui ... ok' not in text
        or 'markup_streams_unicode_spaces_and_inline_runs_in_reading_order ... ok' not in text
        or 'xhtml_uses_summary_after_blank_content_and_keeps_a_wide_list_in_order ... ok' not in text):
        raise Halt('incomplete text experiment')
    return dict(median_linux_rss_kib=peaks,output_comparisons=2816,cases=1024,tests=counts,scripts=2)

def execute(repo,rev,tag):
    old=sp.check_output(['git','show',rev+':'+L],cwd=repo)
    if (repo/L).read_text()!=change(old.decode()):raise Halt('wrong candidate')
    log=I/'logs'/(label(tag)+'-linux.log')
    run(repo,log,'feed-stream',revision=rev,allowed=PATHS,script=script(old))
    return inspect(log),log

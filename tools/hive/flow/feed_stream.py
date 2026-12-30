"""Preserve public text and identity across reader inputs without a collection of every word."""
import subprocess as sp
from graph import I,Halt,label
from feed_text import REV,PATHS,L,WALK
from agents import git,digest
TESTS=r'''    #[test]
    fn markup_streams_unicode_spaces_and_inline_runs_in_reading_order() {
        for (body, expected) in [
            (" 甲<b>乙</b>　<i>丙\u{a0}</i>丁 ", "甲乙 丙 丁"),
            ("A<p><b>B</b>C</p>D<br/>E", "A BC D E"),
            ("A<i> </i><b>\t</b>C<em>D</em>", "A CD"),
            ("a<template>missing</template>b<!--hidden-->c", "abc"),
            ("<div>a<p>b</p>c</div>d", "a b c d"),
        ] {
            let atom = format!(r#"<feed><entry><content type="xhtml"><div>{body}</div></content></entry></feed>"#);
            let rss = format!("<rss><channel><item><description><![CDATA[{body}]]></description></item></channel></rss>");
            for input in [atom.as_bytes(), rss.as_bytes()] {
                let local = read_local_feed(input).unwrap();
                let subscribed = parse_foundation("snapshot", input).unwrap();
                assert_eq!(local.stories, subscribed.stories);
                assert_eq!(local.stories[0].text, expected);
                assert_eq!(local.stories[0].id, digest(expected.as_bytes()));
            }
        }
    }

    #[test]
    fn xhtml_uses_summary_after_blank_content_and_keeps_a_wide_list_in_order() {
        let items = (0..2048).map(|index| index.to_string()).collect::<Vec<_>>();
        let html = format!("<ul><li>{}</li></ul>", items.join("</li><li>"));
        let input = format!(
            r#"<feed><entry><id>today</id><content type="xhtml"><div> <p> </p></div></content>
            <summary type="xhtml"><div>{html}</div></summary></entry></feed>"#
        );
        let feed = read_local_feed(input.as_bytes()).unwrap();
        assert_eq!(feed.stories[0].id, "today");
        assert_eq!(feed.stories[0].text, items.join(" "));
    }

'''
def change(raw):
    a=raw.index('// Walk either parser')
    b=raw.index('fn plain(',a)
    i=raw.index('matches!(',a,b)
    j=raw.index(') {',i,b)+1
    body=WALK.replace('is_block(name)',raw[i:j])
    # Format only this edited function and the extra test block, never existing tests.
    def fmt(text):return sp.check_output(['rustfmt','--edition','2021','--emit','stdout'],input=text.encode(),timeout=12).decode()
    body=fmt(body)+'\n'
    tests=fmt('mod tests {\n'+TESTS+'}\n').removeprefix('mod tests {\n').removesuffix('}\n')+'\n'
    raw=raw[:a]+body+raw[b:]
    marker='    #[test]\n    fn markup_preserves_disclosure_and_form_boundaries()'
    if raw.count(marker)!=1:raise Halt('test marker changed')
    return raw.replace(marker,tests+marker)

def trial():
    repo=I/'verified/feed-stream-lab'
    if git(repo,'rev-parse','HEAD')!=REV or (repo/L).is_symlink():raise Halt('trial changed')
    old=sp.check_output(['git','show',REV+':'+L],cwd=repo).decode()
    new=change(old)
    if (repo/L).read_text() not in (old,new):raise Halt('existing changes')
    if (repo/L).read_text()!=new:(repo/L).write_text(new)
    sp.run(['git','diff','--check'],cwd=repo,check=True)
    print(digest(new.encode()),L,flush=True)
    return repo

if __name__=='__main__':
    import sys
    repo=trial()
    if sys.argv[1]=='smoke':
        from host_checks import run
        print(run(repo,I/'logs/feed-stream-smoke-linux.log','feed-stream',revision=REV,
            allowed=PATHS,script='export CARGO_INCREMENTAL=0; cargo test --offline --locked -p cavetto-host-feeds --lib'))
    else:
        from feed_stream_checks import execute
        print(execute(repo,REV,label(sys.argv[1])))

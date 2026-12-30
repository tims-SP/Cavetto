"""Keep literal handling and format decisions separate from shared HTML/XHTML projection."""
from graph import Halt
import re
ROOT='crates/cavetto-host-feeds/src/'
L=ROOT+'lib.rs'
M=ROOT+'markup.rs'
REV='89ef4094fba1a7250c86168262d4022578276f0d'
PATHS=(L,)
CREATES=(M,)
WALK=r'''// Use the parser's tree directly. One cursor per open element keeps a
// wide list from putting every sibling on the stack at once. Block edges
// and whitespace are emitted only when another visible character follows.
fn project_text<'a, N: Copy, C: Iterator<Item = N>>(
    root: N,
    describe: impl Fn(N) -> Markup<'a>,
    children: impl Fn(N) -> C,
) -> String {
    let mut text = String::new();
    let mut space = false;
    let mut stack = Vec::new();
    let mut current = Some(root);
    loop {
        if let Some(node) = current {
            match describe(node) {
                Markup::Text(value) => {
                    for ch in value.chars() {
                        if ch.is_whitespace() {
                            space = true;
                        } else {
                            if space && !text.is_empty() {
                                text.push(' ');
                            }
                            text.push(ch);
                            space = false;
                        }
                    }
                }
                Markup::Ignore | Markup::Element("script" | "style" | "template") => {}
                Markup::Element(name) => {
                    let block = is_block(name);
                    space |= block;
                    stack.push((children(node), block));
                }
            }
        }
        let Some((siblings, block)) = stack.last_mut() else {
            return text;
        };
        current = siblings.next();
        if current.is_none() {
            space |= *block;
            stack.pop();
        }
    }
}

'''
TESTS=r'''
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_and_xhtml_preserve_words_and_collapse_spaces_across_nodes() {
        for (input, expected) in [
            (" 甲<b>乙</b>　<i>丙\u{a0}</i>丁 ", "甲乙 丙 丁"),
            ("A<p><b>B</b>C</p>D<br/>E", "A BC D E"),
            ("A<i> </i><b>\t</b>C<em>D</em>", "A CD"),
            ("a<template>missing</template>b<!--hidden-->c", "abc"),
            ("<section> <p> </p></section>", ""),
            ("<div>a<p>b</p>c</div>d", "a b c d"),
        ] {
            assert_eq!(plain(input), expected, "HTML: {input}");
            let xml = format!("<div>{input}</div>");
            let doc = roxmltree::Document::parse(&xml).unwrap();
            assert_eq!(rich_text(doc.root_element()), expected, "XHTML: {input}");
        }
    }

    #[test]
    fn wide_lists_keep_every_item_in_document_order() {
        let items = (0..2048).map(|index| index.to_string()).collect::<Vec<_>>();
        let list = format!("<ul><li>{}</li></ul>", items.join("</li><li>"));
        let doc = roxmltree::Document::parse(&list).unwrap();
        assert_eq!(rich_text(doc.root_element()), items.join(" "));
    }
}
'''
def change(original):
    raw=original[L]
    start=raw.index("enum Markup<'a>")
    end=raw.index('struct RawArticle')
    enum=raw[start:raw.index('// Walk either parser',start)]
    block=raw[raw.index('"address" | "article"',start):raw.index(') {',raw.index('"address" | "article"',start))]
    tags=re.findall(r'"([a-z0-9]+)"',block)
    if len(tags)<40 or len(tags)!=len(set(tags)):raise Halt('unexpected block list')
    def block_fn():
        parts=[' | '.join('"'+tag+'"' for tag in tags[i:i+6]) for i in range(0,len(tags),6)]
        return 'fn is_block(name: &str) -> bool {\n    matches!(\n        name,\n        '+'\n            | '.join(parts)+'\n    )\n}\n\n'
    helpers=raw[raw.index('fn plain(',start):end]
    for name in ('plain','rich_text','xml_title'):
        if helpers.count('fn '+name+'(')!=1:raise Halt('ambiguous helper')
        helpers=helpers.replace('fn '+name+'(','pub(super) fn '+name+'(')
    module='//! Text shared by local and subscribed feeds. Do not load linked content.\nuse roxmltree::Node;\n\n'+enum+block_fn()+WALK+helpers.rstrip()+'\n'+TESTS
    lib=raw[:start]+raw[end:]
    if lib.count('mod local;')!=1 or lib.count('use roxmltree::')!=1:raise Halt('module changed')
    lib=lib.replace('mod local;','mod local;\nmod markup;').replace('use roxmltree::','use markup::{plain, rich_text, xml_title};\nuse roxmltree::')
    import subprocess as sp
    formatted=sp.check_output(['rustfmt','--edition','2021','--emit','stdout'],input=module.encode(),timeout=12).decode()
    return {L:lib,M:formatted}

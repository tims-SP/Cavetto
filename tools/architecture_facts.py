"""Extract comparable boundary facts. Paths and enclosing symbols survive line shifts."""
from collections import Counter
from pathlib import Path
import hashlib
import ast
import posixpath
import re

from tree_sitter import Language, Parser
import tree_sitter_javascript as js
import tree_sitter_rust as rust
import tree_sitter_typescript as ts

PARSERS = {k: Parser(Language(v())) for k, v in {
    ".rs": rust.language, ".js": js.language, ".jsx": js.language, ".cjs": js.language,
    ".mjs": js.language, ".ts": ts.language_typescript, ".tsx": ts.language_tsx,
    ".mts": ts.language_typescript, ".cts": ts.language_typescript,
}.items()}
NATIVE = (".java", ".kt", ".swift", ".mm", ".m", ".cc", ".cpp", ".c", ".h")
ROOTS = ("apps/", "packages/", "renderers/", "shared/", "crates/", "platforms/", "tools/", "tests/")
GUARDED = ("crates/cavetto-core/", "crates/cavetto-runtime/", "crates/cavetto-spidermonkey/",
           "crates/cavetto-rune-host-renderer/", "crates/cavetto-rune-web-host/")
TEST = re.compile(r"(^|/)(tests?|__tests__|examples|e2e)/|[./_](test|spec|tests)\.")
SCOPE = {"function_item", "struct_item", "enum_item", "mod_item", "trait_item", "function_declaration",
         "method_definition", "class_declaration", "impl_item", "interface_declaration"}
BUSINESS = re.compile(r"(?i)(?:\b(?:feed_limit|opml_limit|feed_bytes|parse_local_feed|preview_local_opml|export_local_opml|BusinessState|BooksState|ImagesState|VideosState|HomeState|MAX_ARTICLE_BYTES)\b|(?:feed|rss|atom|opml|webdav|subscription|bookshelf|playlist|article|excerpt|bookmark)_|(?:parse|import|refresh|export)_(?:feed|opml|rss|atom|subscriptions?))")
ENGINE = re.compile(r"(?i)^(?:new|create|start|init)?(?:preview|web|local|native|second|alternate|cavetto|rune)*(?:runtime|engine|scene|renderer|RuneUiBackend|SpiderMonkey|RuneHost|WebHost|SpiderMonkeyWorker)(?:::(?:new|default|bind|start|open))?$")
SYSTEM = {"navigator.clipboard.readText",
          "navigator.clipboard.writeText", "navigator.mediaDevices.getUserMedia", "window.showOpenFilePicker",
          "localStorage.setItem", "indexedDB.open", "reqwest::get", "reqwest::Client::new",
          "std::fs::read", "std::fs::write", "std::process::Command::new"}
COMMENTS = {"line_comment", "block_comment", "comment"}


def value(node):
    return node.text.decode() if node else ""


def source(path):
    return ((path.startswith(ROOTS) and path.endswith((*PARSERS, *NATIVE)))
            or (path.startswith(("tools/tests/", "tools/e2e/")) and path.endswith(".py")))


def edge_kind(spec, path, rules):
    """Handle package imports and relative imports from previously exempt platform scripts."""
    pkg = "/".join(spec.split("/")[:2]) if spec.startswith("@") else spec.partition("/")[0]
    resolved = posixpath.normpath(posixpath.join(posixpath.dirname(path), spec))
    if pkg in rules["official_ai_dependencies"]:
        return "AI"
    if pkg in rules["engine_dependencies"] or pkg.startswith("@anomalyco/rune"):
        return "ENGINE"
    if path.startswith(("apps/", "platforms/", "crates/", "packages/ui-kit/")):
        if pkg in ("@cavetto/devtools-redux", "@cavetto/test-sdk") or (
                spec.startswith(".") and resolved.startswith(("packages/cavetto-test-sdk/", "packages/cavetto-devtools-redux/"))):
            return "DEV-IMPORT"
        if spec.startswith(".") and resolved.startswith(("tools/", "tests/")):
            return "REVIEW-IMPORT"
        if spec.startswith(("https:", "http:")):
            return "REVIEW-IMPORT"
        if path.startswith(("platforms/", "crates/")) and resolved.startswith(("apps/", "packages/", "shared/", "renderers/")):
            return "REVIEW-IMPORT"
    return None


def local_require(node):
    """Recognize direct lexical bindings, without treating nested scopes as global."""
    parent = node.parent
    while parent:
        params = parent.child_by_field_name("parameters")
        if params and any(value(arg.child_by_field_name("pattern") or arg) == "require" for arg in params.named_children):
            return True
        if value(parent.child_by_field_name("parameter")) == "require":
            return True
        if parent.type in ("program", "statement_block"):
            for item in parent.named_children:
                if item.type == "function_declaration" and value(item.child_by_field_name("name")) == "require":
                    return True
                if item.type in ("lexical_declaration", "variable_declaration") and any(
                        value(x.child_by_field_name("name")) == "require" for x in item.named_children):
                    return True
        parent = parent.parent
    return False


def inspect_source(path, data, rules):
    """Return a multiset and one example location per fact. No candidate code executes."""
    counts, locations = Counter(), {}
    if not data or not source(path):
        return counts, locations

    def evidence(code, scope, detail, line):
        key = (code, path, scope, detail)
        counts[key] += 1
        locations[key] = line

    def emit(code, scope, detail, line):
        # Unverified matches never get to select an enforcement class.
        evidence("INFO-" + code, scope, detail, line)

    if path.endswith(".py"):
        for n in ast.walk(ast.parse(data)):
            if isinstance(n, ast.Assert) or (isinstance(n, ast.Call) and
                    (getattr(n.func, "attr", "").startswith("assert") or
                     getattr(n.func, "id", "") in ("require", "check", "assert_equal"))):
                evidence("ASSERT", "", ast.dump(n), n.lineno)
        return counts, locations

    if path.endswith(NATIVE):
        for i, line in enumerate(data.decode().splitlines(), 1):
            for token in re.findall(r"\b(?:WebDAV|PROPFIND|OPML|feed-reader|CavettoRuntime|RuneUiBackend|WebView|loadUrl)\b", line):
                emit("NATIVE", "", token, i)
        return counts, locations

    rust_file = path.endswith(".rs")
    root = PARSERS[Path(path).suffix].parse(data).root_node
    if root.has_error and rust_file:
        # Rust grammar 0.24 does not accept cfg on destructured fields. Only
        # mask complete feature attributes in that exact syntactic position.
        stack, patched = [root], bytearray(data)
        while stack:
            item = stack.pop()
            if (item.is_error and item.parent and item.parent.type == "struct_pattern"
                    and re.fullmatch(rb'#\[cfg\(\s*feature\s*=\s*"[a-zA-Z0-9_.+-]+"\s*\)\]', item.text)):
                for i in range(item.start_byte, item.end_byte):
                    if patched[i] != 10:
                        patched[i] = 32
            elif item.has_error:
                stack.extend(item.named_children)
        root = PARSERS[".rs"].parse(bytes(patched)).root_node
    if root.has_error and path.endswith((".tsx", ".jsx")):
        # tree-sitter treats a literal ampersand in JSX prose as a broken entity.
        # Escape only the parser's error span inside JSX text, preserving lines.
        stack, offsets = [root], []
        while stack:
            err = stack.pop()
            if (err.is_error and err.parent and err.parent.type == "jsx_element"
                    and re.fullmatch(rb"& [A-Za-z ]+", err.text)):
                offsets.append(err.start_byte)
            stack.extend(err.named_children)
        for i in sorted(offsets, reverse=True):
            data = data[:i] + b"&amp;" + data[i+1:]
        root = PARSERS[Path(path).suffix].parse(data).root_node
    if root.has_error:
        raise ValueError(f"unparsed production or test syntax: {path}")
    debt = next((area for area, paths in rules["retirement"].items() if path.startswith(tuple(paths))), "")
    app = path.startswith(("apps/", "packages/", "renderers/", "shared/"))
    restricted = path.startswith(GUARDED)
    todo = [(root, "", bool(TEST.search(path)), "")]
    while todo:
        n, scope, test, cfg = todo.pop()
        t = n.type
        if t in COMMENTS:
            continue
        line = n.start_point.row + 1
        name = value(n.child_by_field_name("name"))
        if t in SCOPE:
            if t == "impl_item":
                name = value(n.child_by_field_name("type"))
            if rust_file:
                previous = n.prev_named_sibling
                while previous and previous.type in COMMENTS | {"attribute_item"}:
                    if previous.type == "attribute_item":
                        attr = re.sub(r"\s+", "", value(previous))
                        test |= attr in ("#[cfg(test)]", "#[test]")
                        if attr.startswith("#[cfg("):
                            cfg += attr
                    previous = previous.prev_named_sibling
            scope += "::" + name + cfg
            cfg = ""
        elif t == "variable_declarator" and n.child_by_field_name("value") and n.child_by_field_name("value").type == "arrow_function":
            scope += "::" + name
        todo.extend((child, scope, test, cfg) for child in n.named_children)
        if test:
            if t in ("macro_invocation", "call_expression"):
                fn = value(n.child_by_field_name("macro") or n.child_by_field_name("function"))
                if re.match(r"^(?:assert(?:_eq|_ne|_matches)?|expect|debug_assert(?:_eq|_ne)?)(?:\.|$)", fn):
                    evidence("ASSERT", scope, re.sub(r"\s+", " ", value(n)), line)
            continue
        if rust_file and t in ("token_tree", "field_initializer_list") and n.text.startswith(b"{"):
            # vec! contents are tokens, while ordinary struct literals have named fields.
            fields = {}
            children = n.named_children
            for i, elem in enumerate(children):
                if elem.type == "field_initializer":
                    field, field_value = elem.child_by_field_name("field"), elem.child_by_field_name("value")
                elif elem.type == "identifier" and i + 1 < len(children):
                    field, field_value = elem, children[i + 1]
                else:
                    continue
                if field_value and field_value.type == "string_literal":
                    fields[value(field)] = value(field_value)[1:-1]
            if {"provider_id", "capability_id", "platform_label"} <= fields.keys():
                binding = fields["platform_label"] + "/" + fields["capability_id"]
                # cfg branches can be exclusive. Require resolution review when conditional.
                parent = n.parent
                while parent and parent.type not in ("macro_invocation", "function_item"):
                    parent = parent.parent
                conditional = parent and b"#[cfg" in parent.text
                evidence("REVIEW-CFG" if conditional else "BINDING", scope, binding, line)
                evidence("REVIEW-PROVIDER", scope, binding + "/" + fields["provider_id"], line)
        if debt and t in ("function_item", "function_declaration", "method_definition", "arrow_function"):
            # Preserve literal contents. Whitespace and comments outside literals do not change the key.
            tokens, pending = [], [n]
            while pending:
                part = pending.pop()
                if part.type in COMMENTS:
                    continue
                if not part.child_count or part.type in ("string", "string_literal", "raw_string_literal"):
                    tokens.append(part.text)
                else:
                    pending.extend(part.children)
            evidence("REVIEW-LOGIC", scope, hashlib.sha256(b"\0".join(tokens)).hexdigest(), line)
        if (t == "export_statement" and path.startswith(("packages/", "shared/", "renderers/"))) or (
                rust_file and t in ("function_item", "struct_item", "enum_item", "trait_item", "type_item")
                and any(child.type == "visibility_modifier" and child.text == b"pub" for child in n.named_children)):
            body = n.child_by_field_name("body")
            decl = n.child_by_field_name("declaration")
            if decl and decl.type == "function_declaration":
                body = decl.child_by_field_name("body")
            signature = n.text
            if body and (t == "function_item" or (decl and decl.type == "function_declaration")):
                signature = signature[:body.start_byte - n.start_byte]
            evidence("API", scope, hashlib.sha256(signature).hexdigest(), line)
            if restricted and b"rune::" in signature and not path.startswith("crates/cavetto-rune-"):
                emit("ENGINE-TYPE", scope, name, line)
        if t in ("import_statement", "export_statement"):
            spec = value(n.child_by_field_name("source"))[1:-1]
            if spec:
                code = edge_kind(spec, path, rules)
                if code:
                    evidence(code, scope, spec, line)
        if t in ("call_expression", "new_expression"):
            target = n.child_by_field_name("function") or n.child_by_field_name("constructor")
            call = value(target)
            # Skip outer chains such as foo(x).map_err(). The inner call has its own node.
            if target and target.type in ("identifier", "scoped_identifier", "member_expression", "import", "field_expression"):
                if call == "import" or (call == "require" and not rust_file and not local_require(n)):
                    args = n.child_by_field_name("arguments")
                    if not args or len(args.named_children) != 1 or args.named_children[0].type != "string":
                        evidence("REVIEW-DYNAMIC", scope, call, line)
                    else:
                        spec = value(args.named_children[0])[1:-1]
                        code = edge_kind(spec, path, rules)
                        if code:
                            # require may be shadowed, unlike a static ESM edge.
                            evidence("REVIEW-IMPORT" if call == "require" else code, scope, spec, line)
                if ENGINE.fullmatch(call.split(".")[-1]) or re.search(r"::(?:CavettoRuntime|RuneUiBackend|SpiderMonkey|Scene)::(?:new|bind|default)$", call):
                    emit("ONE", scope, call, line)
                if (app or restricted) and call in SYSTEM:
                    emit("CAP", scope, call, line)
                if rust_file and call.startswith(("cavetto_host_feeds::", "cavetto_host_home::", "cavetto_host_files::dav::")):
                    emit("BUSINESS-CALL", scope, call, line)
                if rust_file and call.endswith((".register_provider", ".set_domain_policy")):
                    emit("RESOLUTION", scope, call, line)
                if app and call in ("eval", "Function", "WebAssembly.instantiate"):
                    emit("DYNAMIC-CALL", scope, call, line)
        if t in ("struct_item", "class_declaration") and re.search(r"(?i)(?:web|preview|second|local|alternate).*(?:runtime|scene|engine|renderer)", name):
            emit("PARALLEL", scope, name, line)
        if t == "member_expression" and app and value(n) in ("process.platform", "navigator.platform", "navigator.userAgent"):
            emit("SIX", scope, value(n), line)
        if t in ("struct_item", "class_declaration") and ENGINE.fullmatch(name):
            emit("ONE", scope, name, line)
        if t == "use_declaration" and re.search(r"\bcavetto_host_(feeds|home)\b|cavetto_host_files::dav|rune::private", value(n)):
            emit("BUSINESS-IMPORT", scope, re.sub(r"\s+", "", value(n)), line)
        if rust_file and t in ("function_item", "struct_item", "enum_item", "const_item", "field_declaration", "enum_variant"):
            if name == "subscriptions" and n.parent and n.parent.type == "field_declaration_list":
                siblings = {value(q.child_by_field_name("name")) for q in n.parent.named_children}
                if siblings.intersection({"last_read", "refresh_policy", "articles", "folders"}):
                    emit("MODEL", scope, "subscription state with reading or refresh fields", line)
            if BUSINESS.search(name) or name in ("subscriptions", "articles", "last_read", "refresh_policy"):
                emit("BUSINESS", scope, name, line)
            if debt:
                evidence("LEGACY-" + debt, scope, name, line)
        if rust_file and t == "field_declaration" and restricted:
            field_type = value(n.child_by_field_name("type"))
            if re.search(r"(BusinessState|Subscription|FeedCache|WebDav|BooksState|Playlist)", field_type, re.I):
                emit("STATE-OWNER", scope, name + " " + field_type, line)
        if not rust_file and debt and t in SCOPE:
            evidence("LEGACY-" + debt, scope, name, line)
        if rust_file and t in ("string_literal", "raw_string_literal"):
            s = value(n).strip('r#"')
            if s in ("PROPFIND", "MKCOL", "PROPPATCH", "DAV:", "rss", "atom", "opml", "feed-reader",
                     "board.collect@1", "article.read@1", "books.library@1", "home.layout@1"):
                emit("POLICY", scope, s, line)
        if t in ("string", "string_literal") and (restricted or debt or path.startswith("platforms/")):
            s = value(n)[1:-1]
            if re.fullmatch(r"[\w.-]+\.json", s):
                emit("STATE", scope, s, line)
    return counts, locations


def added(current, previous, frozen):
    """Compare multiplicities per identity, never net totals across different identities."""
    return current - (previous & frozen)

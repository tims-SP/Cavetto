// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
import { createMemo, createSignal, flush, For, onCleanup, Show } from "solid-js";
import { Action, theme } from "./app.tsx";
import { Input } from "../../packages/ui-kit/solid/index.js";

function tagError(tag: string, tags: readonly string[]) {
  if (tags.length >= 16) return "Remove a tag before adding another.";
  if (!tag) return "";
  if (tags.includes(tag)) return "This tag is already on the image.";
  return imageNameError(tag);
}

export function imageNameError(name: string) {
  if (/[\p{Cc}\p{Cs}]/u.test(name)) return "Use text without control characters.";
  // The standalone VM does not require a global TextEncoder.
  let bytes = 0;
  for (const character of name) {
    const code = character.codePointAt(0) ?? 0;
    bytes += code <= 0x7f ? 1 : code <= 0x7ff ? 2 : code <= 0xffff ? 3 : 4;
    if (bytes > 32) return "Use at most 32 UTF-8 bytes.";
  }
  return "";
}

export function ImageTags(props: {
  tags: readonly string[];
  removing: boolean;
  onDraft: () => void;
  addTag: (tag: string) => void;
  removeTag: (tag: string) => void;
}) {
  type Editor = { draft: string | undefined; pending?: { tag: string; fromDraft: boolean } };
  // Editing or closing the draft cannot retract a submitted tag change.
  const [editor, setEditor] = createSignal<Editor>(previous => {
    const tags = props.tags;
    if (!previous?.pending) return previous ?? { draft: undefined };
    const { draft, pending } = previous;
    if (pending.fromDraft && draft?.trim() === pending.tag && tags.includes(pending.tag)) return { draft: undefined };
    return { draft };
  });
  const editing = () => editor().draft !== undefined;
  const busy = () => !!editor().pending;
  const draft = () => editor().draft ?? "";
  const tag = () => draft().trim();
  const error = createMemo(() => tagError(tag(), props.tags));
  const picked = createMemo(() => props.tags.includes("picked"));
  let mounted = true;
  onCleanup(() => { mounted = false; });
  const canAdd = () => !busy() && !!tag() && !error();
  function edit(draft?: string) {
    flush();
    if (!mounted || props.removing) return;
    if (draft !== undefined && draft !== (editor().draft ?? "")) props.onDraft();
    // Keep the request pending, but a late success no longer owns a draft
    // that was changed, closed, or reopened with the same text.
    setEditor(previous => {
      const { pending } = previous;
      if (previous.draft === draft) return previous;
      return pending?.fromDraft
        ? { draft, pending: { ...pending, fromDraft: false } }
        : { ...previous, draft };
    });
  }
  function changeTag(value: string, intent: "add" | "remove" | "draft", index?: number) {
    flush();
    const name = intent === "draft" ? value.trim() : value;
    if (!mounted || props.removing || busy() || props.tags.includes(name) !== (intent === "remove")) return;
    if (index !== undefined && (!editing() || props.tags[index] !== name)) return;
    if (intent === "draft" && (!editing() || draft() !== value || !canAdd())) return;
    if (intent === "add" && props.tags.length >= 16) return;
    setEditor({ draft: editor().draft, pending: { tag: name, fromDraft: intent === "draft" } });
    if (intent === "remove") props.removeTag(name);
    else props.addTag(name);
  }
  function submitDraft(value: string) {
    changeTag(value, "draft");
  }
  // The draft and outstanding tag change belong to the displayed image. Only the
  // controls retire while the user decides whether to remove that image.
  const controls = () => (
    <column gap={6} minWidth={0}>
      <row gap={6} flexWrap={true}>
        <Show when={picked()} fallback={
          <Action id="image-tag" compact disabled={busy() || props.tags.length >= 16}
            onClick={() => changeTag("picked", "add")}>Tag as picked</Action>
        }>
          <Action id="image-tag" compact disabled={busy()}
            onClick={() => changeTag("picked", "remove")}>Remove picked tag</Action>
        </Show>
        <Show when={!editing()}>
          <Action id="image-tags" compact onClick={() => edit("")}>Edit tags</Action>
        </Show>
      </row>
      <Show when={editing()}>
        <Input id="image-tag-input" name="New image tag" theme={theme().name} placeholder="New tag"
          value={draft()} invalid={!!error()} onInput={edit} onChange={submitDraft} />
        <Show when={error()}>
          <label id="image-tag-error" role="status" color={theme().bad} fontSize={13}>{error()}</label>
        </Show>
        <row gap={6} flexWrap={true}>
          <Action id="image-tag-add" compact primary disabled={!canAdd()}
            onClick={() => submitDraft(draft())}>Add tag</Action>
          <Action id="image-tag-cancel" compact quiet onClick={() => edit()}>Cancel</Action>
        </row>
        <For each={props.tags}>
          {(name, index) => (
            <Action id={"image-tag-remove-" + index()} compact quiet fullWidth disabled={busy()}
              onClick={() => changeTag(name, "remove", index())}>
              {"Remove · " + name}
            </Action>
          )}
        </For>
      </Show>
    </column>
  );
  return <Show when={!props.removing}>{controls()}</Show>;
}

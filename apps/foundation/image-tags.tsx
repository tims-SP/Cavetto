// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
import { createMemo, createSignal, For, Show } from "solid-js";
import { Action, theme } from "./app.tsx";
import { Input } from "../../packages/ui-kit/solid/index.js";

function tagError(tag: string, tags: readonly string[]) {
  if (tags.length >= 16) return "Remove a tag before adding another.";
  if (!tag) return "";
  if (tags.includes(tag)) return "This tag is already on the image.";
  if (/[\p{Cc}\p{Cs}]/u.test(tag)) return "Use text without control characters.";
  // The standalone VM does not require a global TextEncoder.
  let bytes = 0;
  for (const character of tag) {
    const code = character.codePointAt(0) ?? 0;
    bytes += code <= 0x7f ? 1 : code <= 0x7ff ? 2 : code <= 0xffff ? 3 : 4;
    if (bytes > 32) return "Use at most 32 UTF-8 bytes.";
  }
  return "";
}

export function ImageTags(props: { tags: readonly string[]; toggle: (tag: string) => void }) {
  type Editor = { draft: string; pending?: string };
  // This editor is keyed by image. Only a published tag confirms the toggle.
  const [editor, setEditor] = createSignal<Editor | undefined>(previous => {
    const tags = props.tags;
    if (!previous?.pending) return previous;
    return tags.includes(previous.pending) ? undefined : { draft: previous.draft };
  });
  const draft = () => editor()?.draft ?? "";
  const tag = () => draft().trim();
  const error = createMemo(() => tagError(tag(), props.tags));
  const picked = () => props.tags.includes("picked");
  const canAdd = () => !editor()?.pending && !!tag() && !error();
  function add() {
    if (!canAdd()) return;
    const pending = tag();
    setEditor({ draft: draft(), pending });
    props.toggle(pending);
  }
  return (
    <column gap={6} minWidth={0}>
      <row gap={6} flexWrap={true}>
        <Action id="image-tag" compact disabled={!picked() && props.tags.length >= 16}
          onClick={() => props.toggle("picked")}>
          {picked() ? "Remove picked tag" : "Tag as picked"}
        </Action>
        <Show when={!editor()}>
          <Action id="image-tags" compact onClick={() => setEditor({ draft: "" })}>Edit tags</Action>
        </Show>
      </row>
      <Show when={!!editor()}>
        <Input id="image-tag-input" name="New image tag" theme={theme().name} placeholder="New tag"
          value={draft()} invalid={!!error()} onInput={value => setEditor({ draft: value })} />
        <Show when={error()}>
          <label id="image-tag-error" role="status" color={theme().bad} fontSize={13}>{error()}</label>
        </Show>
        <row gap={6} flexWrap={true}>
          <Action id="image-tag-add" compact primary disabled={!canAdd()} onClick={add}>Add tag</Action>
          <Action id="image-tag-cancel" compact quiet onClick={() => setEditor(undefined)}>Cancel</Action>
        </row>
        <For each={props.tags}>
          {(name, index) => (
            <Action id={"image-tag-remove-" + index()} compact quiet fullWidth
              onClick={() => props.tags.includes(name) && props.toggle(name)}>
              {"Remove · " + name}
            </Action>
          )}
        </For>
      </Show>
    </column>
  );
}

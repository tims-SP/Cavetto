// The Board provider owns the source lookup, the authorization lease and the
// durable copy. This projection is confined to the selected article.
import { Show, createEffect, createMemo, createSignal, flush } from "solid-js";
import { Textarea } from "../../packages/ui-kit/solid/index.js";
import { Action, theme } from "./app.tsx";
import { boardByteLength } from "./board-document.ts";

export const BOARD_EDIT_BYTES = 16 * 1024;

interface Document {
  session: string;
  revision: string | null;
  text: string;
  result?: { request: number; status: "saved" | "failed" | "conflict" };
}

function usableDocument(document: Document | undefined): document is Document {
  return typeof document?.session === "string" && document.session.trim() !== "" &&
    typeof document.text === "string" && (document.revision === null ||
      (typeof document.revision === "string" && document.revision.trim() !== ""));
}

export interface BoardArticleEdit {
  id: string;
  grant: string;
  document?: Document;
}

type Send = (action: string, data: Record<string, unknown>) => boolean;

export function BoardArticleEditor(props: {
  projection: () => BoardArticleEdit | undefined;
  send: Send;
}) {
  const [closed, setClosed] = createSignal<string>();
  const [opened] = createSignal<Document | undefined>(previous => {
    const projection = props.projection();
    // During a display interruption keep the draft, but detach its controls.
    if (!projection) return previous;
    const { document } = projection;
    if (!usableDocument(document) || document.session === closed()) return;
    return previous?.session === document.session ? previous : document;
  });
  function open() {
    flush();
    const projection = props.projection();
    if (!projection || opened()) return;
    props.send("board_open_edit", { id: projection.id, grant: projection.grant });
  }
  return (
    <Show when={opened()} keyed fallback={
      <Show when={!!props.projection()}>
        <Action id="board-edit" onClick={open}>Edit article copy</Action>
      </Show>
    }>
      {initial => <ArticleDraft initial={initial}
        projection={() => opened() === initial ? props.projection() : undefined}
        send={props.send} close={() => setClosed(initial.session)} />}
    </Show>
  );
}

function ArticleDraft(props: {
  initial: Document;
  projection: () => BoardArticleEdit | undefined;
  send: Send;
  close: () => void;
}) {
  const [text, setText] = createSignal(props.initial.text);
  const [base, setBase] = createSignal({ revision: props.initial.revision, text: props.initial.text });
  const [pending, setPending] = createSignal<{ request: number; text: string }>();
  // A temporary projection failure can remount the same editing session.
  // Its last receipt still belongs to the host, even though this draft is new.
  const [conflicted, setConflicted] = createSignal(props.initial.result?.status === "conflict");
  const [notice, setNotice] = createSignal("");
  const [discarded, setDiscarded] = createSignal<{ text: string }>();
  const unsaved = createMemo(() => text() === base().text ? undefined : { text: text() });
  const [lastRequest, setLastRequest] = createSignal(props.initial.result?.request ?? 0);
  const exhausted = () => !Number.isSafeInteger(lastRequest()) || lastRequest() < 0 || lastRequest() >= Number.MAX_SAFE_INTEGER;

  const current = () => {
    const projection = props.projection();
    const document = projection?.document;
    return usableDocument(document) && document.session === props.initial.session ? document : undefined;
  };
  const invalid = () => boardByteLength(text()) > BOARD_EDIT_BYTES || /[\uD800-\uDFFF]/u.test(text());
  const changed = () => {
    const document = current();
    return conflicted() || !document || document.revision !== base().revision || document.text !== base().text;
  };
  const canEdit = () => !pending() && !changed() && !exhausted();
  const canSave = () => canEdit() && !invalid() && text() !== base().text;

  createEffect(() => ({
    document: current(), attempt: pending(), revision: base().revision,
    next: exhausted() ? undefined : lastRequest() + 1,
  }), ({ document, attempt, revision, next }) => {
    const result = document?.result;
    if (!document || !result) return;
    // A remounted session can still receive the previous draft's result.
    // Advance its sequence, but never credit that write to the current text.
    if (!attempt && next !== undefined && result.request === next) {
      setLastRequest(result.request);
      if (result.status !== "failed") setConflicted(true);
      return;
    }
    if (!attempt || result.request !== attempt.request) return;
    setPending(undefined);
    if (result.status === "saved" && document.revision !== null && document.revision !== revision &&
        document.text === attempt.text) {
      setBase({ revision: document.revision, text: document.text });
      setNotice("Article copy saved.");
    } else if (result.status === "conflict") {
      setConflicted(true);
    } else {
      setNotice("Could not save the article copy.");
    }
  });

  function revert(draft: { text: string }) {
    flush();
    if (!canEdit() || unsaved() !== draft) return;
    setDiscarded(draft);
    setText(base().text);
    setNotice("");
  }

  function undoRevert(draft: { text: string }) {
    flush();
    if (!canEdit() || discarded() !== draft || text() !== base().text) return;
    setText(draft.text);
    setDiscarded(undefined);
    setNotice("");
  }

  function close() {
    // A save may have started in this batch before Close became disabled.
    flush();
    if (current() && !pending()) props.close();
  }

  function save() {
    // Apply queued selection and access changes before reading the draft.
    flush();
    const projection = props.projection();
    const document = current();
    if (!projection || !document || !canSave()) return;
    const attempt = { request: lastRequest() + 1, text: text() };
    // A removal may already own this drain. Only a queued save gets a receipt.
    if (!props.send("board_save_edit", {
      id: projection.id, grant: projection.grant, session: document.session,
      revision: base().revision, ...attempt,
    })) return;
    setLastRequest(attempt.request);
    setPending(attempt);
    setNotice("");
  }

  return (
    <Show when={!!current()}>
      <column id="board-article-editor" width="full" gap={8}>
        <Textarea id="board-edit-text" name="Article copy" height={160} theme={theme().name}
          value={text()} readOnly={!canEdit()} invalid={invalid()}
          onInput={value => {
            if (!canEdit()) return;
            if (value !== text()) setDiscarded(undefined);
            setText(value);
            setNotice("");
          }} />
        <row gap={8} flexWrap={true}>
          <Action id="board-edit-save" primary disabled={!canSave()} onClick={save}>Save article copy</Action>
          <Show when={canEdit() && unsaved()} keyed>{draft => (
            <Action id="board-edit-revert" quiet onClick={() => revert(draft)}>Revert changes</Action>
          )}</Show>
          <Show when={canEdit() && text() === base().text && discarded()} keyed>{draft => (
            <Action id="board-edit-undo-revert" quiet onClick={() => undoRevert(draft)}>Undo revert</Action>
          )}</Show>
          <Action id="board-edit-close" quiet disabled={!!pending()} onClick={close}>Close editor</Action>
        </row>
        <Show when={!canEdit() || invalid() || notice() || canSave()}>
          <label id="board-edit-status" color={theme().muted}>
            {pending() ? "Saving article copy…" :
              invalid() ? "Use valid text up to 16 KiB." :
              changed() ? "The saved copy changed. Reopen the editor to load it." :
              exhausted() ? "Reopen the editor to save more changes." :
              notice() || (canSave() ? "Unsaved changes. Closing the editor or switching articles will discard your changes." : "")}
          </label>
        </Show>
      </column>
    </Show>
  );
}

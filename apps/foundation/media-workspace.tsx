// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
import { createMemo, createSignal, flush, Show } from "solid-js";
import { Action, theme } from "./app.tsx";
import { WorkList } from "./work-list.tsx";
import { publicMediaReceipt, receiptText, type createImportCursor, type createRemoval } from "./media-selection.ts";

type Library = "book" | "image" | "video";

interface ImportProps {
  id: Library;
  candidates: ReturnType<typeof createImportCursor>;
  available: boolean;
  onImport?: (() => void) | undefined;
}

export function MediaImport(props: ImportProps) {
  const [browse, setBrowse] = createSignal<"all" | "exports">();
  // Only offer paths returned by this provider's own Home scan.
  const exports = createMemo(() => props.candidates.items().filter(path => {
    if (props.id === "image") return /^Documents\/images\/image-[0-9a-f]{16}\.png$/.test(path);
    if (props.id === "book") {
      return /^(?:Documents|Archive)\/(?:article|excerpt)-[0-9a-f]{16}\.txt$/.test(path)
        || /^Documents\/books\/excerpt-[0-9a-f]{12}\.md$/.test(path);
    }
    return false;
  }));
  const choices = () => browse() === "exports" ? exports() : props.candidates.items();
  const latest = () => props.candidates.recent() === props.candidates.item();
  const title = () => props.id === "video" ? "Add video" : "Import " + props.id;
  const hint = () => props.available
    ? "All available " + props.id + "s " + (props.id === "video" ? "added." : "imported.")
    : "Open Files to add " + props.id + "s to your library.";
  function importFile(path: string) {
    flush();
    if (!browse() && props.candidates.item() === path) props.onImport?.();
  }
  function choose(path: string, index: number) {
    flush();
    if (choices()[index] !== path) return;
    props.candidates.pin(path);
    setBrowse(undefined);
  }
  return (
    <column minWidth={0} gap={8}>
      <row align="center" minWidth={0} flexWrap={true} gap={8}>
        <column width={204} flexGrow={1} flexShrink={1} minWidth={160} gap={3}>
          <Show when={props.candidates.item()}>
            <label id={props.id + "-origin"} fontSize={12} color={theme().muted}>
              {latest() ? "Latest from Files" : "From Home"}
            </label>
          </Show>
          <label id={props.id + "-candidate"} fontSize={14} color={theme().ink}>
            {props.candidates.item() ?? hint()}
          </label>
        </column>
        <Show when={!browse() && props.candidates.recent() && !latest()}>
          <Action id={props.id + "-latest"} compact quiet onClick={() => props.candidates.follow()}>Use latest</Action>
        </Show>
        <Show when={!browse() && exports().length}>
          <Action id={props.id + "-exports"} compact quiet onClick={() => setBrowse("exports")}>
            {props.id === "book" ? "Saved articles & excerpts" : "Exported images"}
          </Action>
        </Show>
        <Show when={browse() || props.candidates.count() > 1}>
          <Action id={props.id + "-browse"} compact quiet onClick={() => setBrowse(browse() ? undefined : "all")}>
            {browse() ? "Cancel" : "Browse files"}
          </Action>
        </Show>
        <Show when={!browse() && props.candidates.count() > 1}>
          <Action id={props.id + "-file-prev"} compact quiet onClick={() => props.candidates.move(-1)}>Previous file</Action>
          <Action id={props.id + "-file-next"} compact quiet onClick={() => props.candidates.move(1)}>Next file</Action>
        </Show>
        <Show when={!browse() && props.candidates.item()} keyed>
          {path => (
            <Action id={props.id + "-import"} primary disabled={!props.onImport}
              onClick={() => importFile(path)}>{title()}</Action>
          )}
        </Show>
      </row>
      <Show when={browse()}>
        <Show when={browse() === "exports"}>
          <label id={props.id + "-exports-heading"} color={theme().muted} fontSize={13}>
            {exports().length ? "Choose a saved copy to import." : "No more saved copies to import."}
          </label>
        </Show>
        <WorkList id={props.id + "-source"} items={choices()} itemKey={path => path}
          selected={undefined} fullTitles title={path => path} placeholder={"Find " + props.id + " files in Home"}
          onPick={choose} />
      </Show>
    </column>
  );
}

interface RemovalProps {
  id: Library;
  removal: ReturnType<typeof createRemoval>;
  label: string;
  warning: string;
}

export function RemoveItem(props: RemovalProps) {
  return (
    <Show when={props.removal()} keyed>
      {control => (
        <Show when={control.pending()} fallback={
          <row>
            <Action id={props.id + "-remove"} danger onClick={control.ask}>{props.label}</Action>
          </row>
        }>
          <column gap={8} padding={10} radius={9} background={theme().surface} minWidth={0}>
            <label id={props.id + "-warning"} color={theme().ink} fontSize={14}>{props.warning}</label>
            <row flexWrap={true} gap={8}>
              <Action id={props.id + "-remove-cancel"} onClick={control.cancel}>Cancel</Action>
              <Action id={props.id + "-remove-confirm"} danger onClick={control.confirm}>Confirm removal</Action>
            </row>
          </column>
        </Show>
      )}
    </Show>
  );
}

interface FeedbackProps {
  id: Library;
  status: string | undefined;
  receipt: Record<string, unknown> | null | undefined;
}

export function MediaFeedback(props: FeedbackProps) {
  return (
    <row align="center" minWidth={0} flexWrap={true} gap={8}>
      <label id={props.id + "-status"} color={theme().muted} fontSize={13}>{props.status || "Ready"}</label>
      <Show when={props.receipt}>
        <label id={props.id + "-receipt"} value={JSON.stringify(publicMediaReceipt(props.receipt))}
          color={theme().ink} fontSize={13}>{receiptText(props.receipt)}</label>
      </Show>
    </row>
  );
}

export function RecoveryStatus(props: Pick<FeedbackProps, "id" | "status">) {
  const title = "Content verified. Original export unconfirmed.";
  return <>
    <label id={props.id + "-status"} color={theme().muted}>{title}</label>
    <Show when={props.status && props.status !== title}>
      <label id={props.id + "-action-status"} role="status" color={theme().muted}>{props.status}</label>
    </Show>
  </>;
}

// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
import { Show } from "solid-js";
import { Action, theme } from "./app.tsx";
import { receiptText, type createImportCursor, type createRemoval } from "./media-selection.ts";

type Library = "book" | "image" | "video";

interface ImportProps {
  id: Library;
  candidates: ReturnType<typeof createImportCursor>;
  available: boolean;
  onImport: () => void;
}

export function MediaImport(props: ImportProps) {
  const title = () => props.id === "video" ? "Add video" : "Import " + props.id;
  const hint = () => props.available
    ? "All available " + props.id + "s " + (props.id === "video" ? "added." : "imported.")
    : "Open Files to add " + props.id + "s to your library.";
  return (
    <row align="center" minWidth={0} flexWrap={true} gap={8}>
      <column width={204} flexGrow={1} flexShrink={1} minWidth={160} gap={3}>
        <Show when={props.candidates.item()}>
          <label fontSize={12} color={theme().muted}>From Home</label>
        </Show>
        <label id={props.id + "-candidate"} fontSize={14} color={theme().ink}>
          {props.candidates.item() ?? hint()}
        </label>
      </column>
      <Show when={props.candidates.count() > 1}>
        <Action id={props.id + "-file-prev"} compact quiet onClick={() => props.candidates.move(-1)}>Previous file</Action>
        <Action id={props.id + "-file-next"} compact quiet onClick={() => props.candidates.move(1)}>Next file</Action>
      </Show>
      <Show when={props.candidates.item()}>
        <Action id={props.id + "-import"} primary onClick={props.onImport}>{title()}</Action>
      </Show>
    </row>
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
    <Show when={props.removal.pending()} fallback={
      <row>
        <Action id={props.id + "-remove"} danger onClick={props.removal.ask}>{props.label}</Action>
      </row>
    }>
      <column gap={8} padding={10} radius={9} background={theme().surface} minWidth={0}>
        <label id={props.id + "-warning"} color={theme().ink} fontSize={14}>{props.warning}</label>
        <row flexWrap={true} gap={8}>
          <Action id={props.id + "-remove-cancel"} onClick={props.removal.cancel}>Cancel</Action>
          <Action id={props.id + "-remove-confirm"} danger onClick={props.removal.confirm}>Confirm removal</Action>
        </row>
      </column>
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
        <label id={props.id + "-receipt"} value={JSON.stringify(props.receipt)}
          color={theme().ink} fontSize={13}>{receiptText(props.receipt)}</label>
      </Show>
    </row>
  );
}

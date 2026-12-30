// Spec: docs/product/features/FTR-ECO-003-article-save.md
import { createMemo, Show } from "solid-js";
import { CodeBlock } from "../../packages/ui-kit/solid/index.js";
import { theme } from "./app.tsx";

interface FileReceiptDetailsProps {
  /** Files' receiptKey(), which includes the available task and path identity. */
  readonly receiptKey: string;
  /** Files' receiptValue() after publicReceipt() has filtered provider state. */
  readonly receiptValue: string | undefined;
}

function readDetails(value: string | undefined) {
  if (!value) return;
  let parsed: unknown;
  try {
    parsed = JSON.parse(value);
  } catch {
    return;
  }
  if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) return;
  if (Object.keys(parsed).some(key => !["status", "file", "bytes", "sha256"].includes(key))) return;

  const { status, file, bytes, sha256 } = parsed as Record<string, unknown>;
  if (status !== "saved" && status !== "recovered" && status !== "conflict") return;
  if ((file !== undefined && typeof file !== "string")
    || (bytes !== undefined && typeof bytes !== "number")
    || (sha256 !== undefined && typeof sha256 !== "string")) return;
  if (!file && !sha256) return;
  if (status === "conflict" && (bytes !== undefined || sha256 !== undefined)) return;
  return { status, file, bytes, sha256, value };
}

/** Read-only contents for Files' existing Show receipt disclosure. */
export function FileReceiptDetails(props: FileReceiptDetailsProps) {
  const key = createMemo(() => props.receiptKey);
  const value = createMemo(() => props.receiptValue);
  const receipt = createMemo(() => key() ? readDetails(value()) : undefined);
  return (
    <Show when={receipt()} keyed>
      {current => (
        <column id="file-receipt-details" gap={6}>
          <label id="file-receipt-detail-status" color={theme().ink}>Status · {current.status}</label>
          <Show when={current.file}>
            {file => <label id="file-receipt-path" selectable color={theme().ink}>{file()}</label>}
          </Show>
          <Show when={current.bytes !== undefined}>
            <label id="file-receipt-detail-bytes" color={theme().ink}>Bytes · {current.bytes}</label>
          </Show>
          <Show when={current.sha256}>
            {digest => (
              <column gap={4}>
                <label color={theme().ink}>SHA-256</label>
                <label id="file-digest" selectable color={theme().ink} fontSize={13}>{digest().match(/.{1,16}/g)?.join(" ")}</label>
              </column>
            )}
          </Show>
          <CodeBlock id="file-receipt-code" code={current.value} />
        </column>
      )}
    </Show>
  );
}

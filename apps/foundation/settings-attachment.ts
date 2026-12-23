// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
import { createSignal, onCleanup } from "solid-js";

type Receiver = NonNullable<typeof globalThis.__cavettoReceive>;
const mounted = new WeakMap<Receiver, (name: string, size: number) => void>();
const attempted = new WeakSet<object>();

/** Keep only the receipt for the lifetime of this Settings page. */
export function createSettingsAttachment() {
  const [receipt, setReceipt] = createSignal("");
  const receiver = globalThis.__cavettoReceive;
  if (receiver) {
    const attach = (name: string, size: number) => {
      setReceipt(`Attached: ${name} (${size} ${size === 1 ? "byte" : "bytes"})`);
    };
    mounted.set(receiver, attach);
    onCleanup(() => {
      if (mounted.get(receiver) === attach) mounted.delete(receiver);
    });
  }
  return receipt;
}

/** The host owns approval, generation checks and one-shot take(). Never open a path here. */
export function receiveSettingsAttachment(receiver: Receiver, message: object): boolean {
  if (attempted.has(message)) return false;
  // A rejected delivery must not become eligible when Settings reopens.
  attempted.add(message);
  if (receiver !== globalThis.__cavettoReceive) return false;
  const attach = mounted.get(receiver);
  if (!attach || !("name" in message) || !("bytes" in message)) return false;
  const { name, bytes } = message;
  if (typeof name !== "string" || !name || name.length > 255 || name === "." || name === ".." ||
      /[\/\\:\p{Cc}\p{Cf}]/u.test(name) || !Array.isArray(bytes) ||
      !bytes.length || bytes.length > 64 * 1024) return false;
  for (const byte of bytes) {
    if (!Number.isInteger(byte) || byte < 0 || byte > 255) return false;
  }
  attach(name, bytes.length);
  return true;
}

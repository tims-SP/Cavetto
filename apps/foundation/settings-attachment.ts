// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
import { createSignal, onCleanup } from "solid-js";

type Receiver = NonNullable<typeof globalThis.__cavettoReceive>;
interface Target {
  appId: "settings";
  instance: string;
  generation: number;
}

function isTarget(value: unknown): value is Target {
  return !!value && typeof value === "object" && "appId" in value && value.appId === "settings" &&
    "instance" in value && typeof value.instance === "string" && value.instance.length > 0 &&
    "generation" in value && typeof value.generation === "number" &&
    Number.isSafeInteger(value.generation) && value.generation > 0;
}

const mounted = new WeakMap<Receiver, (target: Target, request: number, name: string, size: number) => boolean>();
const attempted = new WeakSet<object>();

/** Keep only the receipt for the lifetime of this Settings page. */
export function createSettingsAttachment(workspace: () => unknown) {
  const [receipt, setReceipt] = createSignal("");
  const receiver = globalThis.__cavettoReceive;
  if (receiver) {
    let lastRequest = 0;
    const attach = (target: Target, request: number, name: string, size: number) => {
      const page = workspace();
      if (!page || typeof page !== "object" || !("section" in page) || page.section !== "settings" ||
          !("fileDrop" in page) || !isTarget(page.fileDrop) ||
          page.fileDrop.instance !== target.instance || page.fileDrop.generation !== target.generation ||
          request <= lastRequest) return false;
      lastRequest = request;
      setReceipt(`Attached: ${name} (${size} ${size === 1 ? "byte" : "bytes"})`);
      return true;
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
  if (!attach || !("target" in message) || !isTarget(message.target) ||
      !("request" in message) || typeof message.request !== "number" ||
      !Number.isSafeInteger(message.request) || message.request < 1 ||
      !("name" in message) || !("bytes" in message)) return false;
  const { name, bytes } = message;
  if (typeof name !== "string" || !name || name.length > 255 || name === "." || name === ".." ||
      /[\/\\:\p{Cc}\p{Cf}]/u.test(name) || !Array.isArray(bytes) ||
      !bytes.length || bytes.length > 64 * 1024) return false;
  for (const byte of bytes) {
    if (!Number.isInteger(byte) || byte < 0 || byte > 255) return false;
  }
  return attach(message.target, message.request, name, bytes.length);
}

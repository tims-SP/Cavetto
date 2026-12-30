// Carousel policy for the Scene Host's captured drag samples.
interface DragMotion {
  phase: "start" | "move" | "end";
  gesture: string;
  delta: [number, number];
  velocity: [number, number];
  size: [number, number];
}

interface DragCancel {
  phase: "cancel";
  gesture: string;
}

function coordinates(value: unknown): value is [number, number] {
  return Array.isArray(value) && value.length === 2 && Number.isFinite(value[0]) && Number.isFinite(value[1]);
}

export function readCarouselDrag(value: unknown): DragMotion | DragCancel | undefined {
  if (!value || typeof value !== "object" || !("gesture" in value) || typeof value.gesture !== "string"
      || !value.gesture || !("phase" in value)) return;
  const { gesture, phase } = value;
  if (phase === "cancel") return { gesture, phase };
  if (phase !== "start" && phase !== "move" && phase !== "end") return;
  if (!("delta" in value) || !coordinates(value.delta) || !("velocity" in value) || !coordinates(value.velocity)
      || !("size" in value) || !coordinates(value.size) || value.size.some(side => side <= 0)) return;
  return { phase, gesture, delta: value.delta, velocity: value.velocity, size: value.size };
}

export function carouselOffset(sample: DragMotion, previous: boolean, next: boolean): number {
  const [x, y] = sample.delta;
  const [width] = sample.size;
  if (Math.abs(x) <= Math.abs(y)) return 0;
  return Math.max(next ? -width : 0, Math.min(previous ? width : 0, x));
}

export function carouselSnap(sample: DragMotion, previous: boolean, next: boolean): -1 | 1 | undefined {
  const offset = carouselOffset(sample, previous, next);
  if (offset === 0) return;
  const distance = Math.abs(offset);
  const velocity = Math.sign(offset) * sample.velocity[0];
  if (velocity <= -500) return;
  if (distance > sample.size[0] * 0.35 || (distance >= 24 && velocity >= 500)) {
    return offset < 0 ? 1 : -1;
  }
}

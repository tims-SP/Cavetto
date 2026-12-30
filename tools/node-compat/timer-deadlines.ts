// Spec: docs/specs/node-compat.md
// Schedule IDs allow eager cancellation and break ties unless an enqueue order is supplied.
export class TimerDeadlines {
  private readonly heap: number[] = [];
  private readonly pos = new Map<number, number>();
  private readonly deadlines = new Map<number, number>();
  private readonly orders = new Map<number, number>();

  private less(a: number, b: number): boolean {
    const da = this.deadlines.get(a)!, db = this.deadlines.get(b)!;
    return da < db || (da === db && this.orders.get(a)! < this.orders.get(b)!);
  }

  private swap(i: number, j: number): void {
    const a = this.heap[i]!, b = this.heap[j]!;
    this.heap[i] = b; this.heap[j] = a;
    this.pos.set(a, j); this.pos.set(b, i);
  }

  private up(i: number): void {
    while (i > 0) {
      const p = (i - 1) >> 1;
      if (!this.less(this.heap[i]!, this.heap[p]!)) break;
      this.swap(i, p); i = p;
    }
  }

  private down(i: number): void {
    const n = this.heap.length;
    for (;;) {
      const l = i * 2 + 1, r = l + 1;
      let m = i;
      if (l < n && this.less(this.heap[l]!, this.heap[m]!)) m = l;
      if (r < n && this.less(this.heap[r]!, this.heap[m]!)) m = r;
      if (m === i) return;
      this.swap(i, m); i = m;
    }
  }

  add(id: number, deadline: number, order = id): void {
    if (this.pos.has(id)) this.remove(id);
    const i = this.heap.length;
    this.deadlines.set(id, deadline);
    this.orders.set(id, order);
    this.heap[i] = id;
    this.pos.set(id, i);
    this.up(i);
  }

  remove(id: number): void {
    const i = this.pos.get(id);
    if (i === undefined) return;
    this.pos.delete(id);
    this.deadlines.delete(id);
    this.orders.delete(id);
    const last = this.heap.pop()!;
    if (i < this.heap.length) {
      this.heap[i] = last;
      this.pos.set(last, i);
      this.down(i);
      this.up(i);
    }
  }

  firstDue(now: number): number | undefined {
    const id = this.first();
    return id !== undefined && this.deadlines.get(id)! <= now ? id : undefined;
  }

  firstDeadline(): number | undefined {
    const id = this.first();
    return id === undefined ? undefined : this.deadlines.get(id);
  }

  first(): number | undefined {
    return this.heap.length ? this.heap[0] : undefined;
  }
}

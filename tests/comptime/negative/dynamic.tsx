export function Invalid(props: { width: number }) {
  return <label>{comptime(() => props.width)}</label>;
}
Object.assign(globalThis, { Invalid });

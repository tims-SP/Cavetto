// Solid 2 universal renderer compiles JSX to host primitives without DOM JSX typings.
// This local declaration gives TS enough shape for the app's host elements until a shared
// universal JSX typings package is adopted.
declare global {
  namespace JSX {
    // universal renderer host nodes are opaque JS objects here; without a Solid JSX element type, TS cannot infer children props.
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    type Element = any;
    interface IntrinsicElements {
      [elementName: string]: Record<string, unknown>;
    }
    interface IntrinsicAttributes {
      [attributeName: string]: unknown;
    }
  }
}

export {};

// Solid 2 universal renderer compiles JSX to host primitives without DOM JSX typings.
declare global {
  namespace JSX {
    // universal renderer host nodes are opaque JS objects in this app; a shared Solid universal JSX typing package is still pending.
    type Element = any;
    interface IntrinsicElements {
      [elementName: string]: Record<string, unknown>;
    }
    interface IntrinsicAttributes {
      [attributeName: string]: unknown;
    }
    interface ElementChildrenAttribute {
      children: {};
    }
  }
}

export {};

/**
 * Solid 2 universal 渲染器的 JSX 类型入口。
 * 渲染器中立类型（Element 等）统一取自 solid-js；应用通过 tsconfig 的
 * `jsxImportSource: "@cavetto/renderer-solid"` 使用本命名空间，不再各自声明全局 JSX。
 */
import type { Element as SolidElement } from "solid-js";

export namespace JSX {
  type Element = SolidElement;
  interface IntrinsicElements {
    [elementName: string]: Record<string, unknown>;
  }
  interface IntrinsicAttributes {
    [attributeName: string]: unknown;
  }
  interface ElementChildrenAttribute {
    children: Record<string, never>;
  }
}

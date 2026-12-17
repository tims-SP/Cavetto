/**
 * 开发态 JSX 运行时类型入口。
 * 与 jsx-runtime.d.ts 保持相同的 JSX 命名空间（两份声明内容需同步）。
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

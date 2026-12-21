// Spec: docs/product/features/FTR-ECO-002-foundation-workspace.md (FTR-ECO-002)
import { type applications, theme } from "./app.tsx";

type Point = readonly [number, number];
type Control = Point | readonly [number, number, number, number] |
  readonly [number, number, number, number, number, number];
type Outline = readonly [Point, ...Control[]];
type AppName = (typeof applications)[number]["id"];

// The two contours share the official 240 × 200 coordinate system.
// The UI test checks both paths and palettes against assets/brand/cavetto.
const brand: readonly Outline[] = [
  [[120, 7], [126, 7, 132, 9, 138, 12], [204, 45], [213, 50, 213, 58, 204, 63],
    [130, 100], [124, 103, 116, 103, 110, 100], [36, 63], [27, 58, 27, 50, 36, 45],
    [102, 12], [108, 9, 114, 7, 120, 7]],
  [[61, 78], [52, 78, 46, 84, 46, 93], [46, 139], [46, 148, 51, 155, 60, 160],
    [108, 185], [116, 189, 124, 189, 132, 185], [194, 153], [202, 149, 207, 142, 207, 133],
    [207, 121], [207, 112, 200, 108, 192, 112], [125, 147], [120, 150, 115, 150, 110, 147],
    [80, 131], [73, 127, 70, 122, 70, 114], [70, 93], [70, 84, 64, 78, 55, 78]],
];

const card: Outline = [[5, 4], [19, 4], [22, 4, 22, 7], [22, 17], [22, 20, 19, 20],
  [5, 20], [2, 20, 2, 17], [2, 7], [2, 4, 5, 4]];

// Keep the six marks on the same 24-pixel grid. The enclosing button owns
// the accessible name, keyboard activation and pointer event.
const marks: Record<AppName, readonly Outline[]> = {
  reader: [card, [[6, 8], [11, 8], [11, 12], [6, 12], [6, 8]],
    [[15, 8], [18, 8]], [[15, 12], [18, 12]], [[6, 16], [18, 16]]],
  board: [card, [[7, 9], [7, 15]], [[12, 9], [12, 12]], [[17, 9], [17, 16]]],
  files: [[[3, 9], [21, 9]], [[5, 20], [19, 20], [22, 20, 22, 17], [22, 9], [22, 6, 19, 6],
    [12, 6], [9, 3], [5, 3], [2, 3, 2, 6], [2, 17], [2, 20, 5, 20]]],
  images: [card, [[3, 18], [8, 13], [12, 17], [17, 11], [22, 16]],
    [[10, 9], [10, 7, 8, 7], [6, 7, 6, 9], [6, 11, 8, 11], [10, 11, 10, 9]]],
  books: [[[12, 6], [7, 3, 2, 5], [2, 19], [7, 17, 12, 20], [17, 17, 22, 19],
    [22, 5], [17, 3, 12, 6], [12, 20]]],
  video: [card, [[10, 8], [16, 12], [10, 16], [10, 8]]],
};

function paint(paths: readonly Outline[], hex: string, filled = false) {
  const [r, g, b] = [1, 3, 5].map(i => parseInt(hex.slice(i, i + 2), 16) / 255);
  const d = filled ? 10 : 1;
  return paths.map(([first, ...rest]) => ({
    kind: "path", color: { r, g, b, a: 1 }, fill: filled, stroke_width: filled ? 0 : 1.7,
    line_cap: "round", line_join: "round",
    ops: [
      { op: "move_to", x: first[0] / d, y: first[1] / d },
      ...rest.map(p => {
        if (p.length === 2) return { op: "line_to", x: p[0] / d, y: p[1] / d };
        if (p.length === 4) return { op: "curve_to", cx: p[0] / d, cy: p[1] / d, x: p[2] / d, y: p[3] / d };
        return { op: "cubic_to", cp1x: p[0] / d, cp1y: p[1] / d, cp2x: p[2] / d, cp2y: p[3] / d,
          x: p[4] / d, y: p[5] / d };
      }),
      ...(filled ? [{ op: "close" }] : []),
    ],
  }));
}

export function BrandMark() {
  return (
    <custom_paint id="home-brand" width={24} height={20} flexShrink={0}
      paintCommands={paint(brand, theme().name === "dark" ? "#F4F1EA" : "#272926", true)} />
  );
}

export function AppMark(props: { name: AppName }) {
  return (
    <custom_paint id={"home-mark-" + props.name} width={24} height={24} flexShrink={0}
      paintCommands={paint(marks[props.name], theme().ink)} />
  );
}

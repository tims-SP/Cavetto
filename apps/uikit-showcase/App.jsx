import { createSignal, Show } from "solid-js";
import * as UI from "../../packages/ui-kit/solid/index.jsx";
import { themes } from "../../packages/ui-kit/tokens.js";
import { emitAnimation, findById, getRoot } from "../../shared/scene.js";

export default function ShowcaseApp() {
  const [section, setSection] = createSignal("base");
  const [checked, setChecked] = createSignal(false);
  const [switched, setSwitched] = createSignal(true);
  const [dialogOpen, setDialogOpen] = createSignal(false);
  const [selected, setSelected] = createSignal("a");
  const [sliderVal, setSliderVal] = createSignal(42);
  const [page, setPage] = createSignal(1);
  const [springExpanded, setSpringExpanded] = createSignal(false);

  return (
    <UI.ScrollArea id="uikit-showcase-root" height={780} width={1240} textRenderingMode="subpixel">
      <column gap={12} padding={16} background={themes.dark.background} color={themes.dark.foreground}>
        <row justify="between" align="center" gap={8}>
          <UI.Typography id="uikit-title" variant="h2">Cavetto UI Kit 66-Component WebGL2 Showcase</UI.Typography>
          <UI.ButtonGroup id="showcase-tabs-btns">
            <UI.Button id="tab-base-btn" size="sm" onClick={() => setSection("base")}>Base & Inputs</UI.Button>
            <UI.Button id="tab-overlays-btn" size="sm" onClick={() => setSection("overlays")}>Overlays & Data</UI.Button>
            <UI.Button id="showcase-open-dialog-btn" size="sm" variant="secondary" onClick={() => setDialogOpen(true)}>
              Open Showcase Dialog
            </UI.Button>
          </UI.ButtonGroup>
        </row>

        <UI.Badge id="showcase-section-badge">{`section:${section()} checked:${checked()} selected:${selected()}`}</UI.Badge>

        <Show when={section() === "base"}>
          <column id="showcase-base-panel" gap={8}>
            <UI.Alert id="uk-alert" title="66-Component Parity">Rendered in Chrome gpui_web WASM</UI.Alert>
            <UI.Card id="uk-card" title="Base & Inputs">
              <row gap={8}>
                <UI.Button id="uk-btn" onClick={() => setChecked((v) => !v)}>Button</UI.Button>
                <UI.Checkbox id="uk-checkbox" label="Agree" checked={checked()} onCheckedChange={setChecked} />
                <UI.Switch id="uk-switch" label="Enabled" checked={switched()} onCheckedChange={setSwitched} />
                <UI.Toggle id="uk-toggle" pressed={checked()} onPressedChange={setChecked}>Toggle</UI.Toggle>
                <UI.ToggleGroup id="uk-togglegroup" items={[{ value: "a", label: "A" }, { value: "b", label: "B" }]} value={selected()} onValueChange={setSelected} />
              </row>
              <row gap={8}>
                <UI.AspectRatio id="uk-aspect" ratio={16 / 9}><UI.Avatar id="uk-avatar" fallback="GP" /></UI.AspectRatio>
                <UI.Breadcrumb id="uk-breadcrumb" items={[{ label: "Home" }, { label: "UIKit" }]} />
                <UI.Empty id="uk-empty" title="EmptyState" />
                <UI.Item id="uk-item" label="ListItem" />
                <UI.Kbd id="uk-kbd">Ctrl+K</UI.Kbd>
                <UI.Marker id="uk-marker" label="v1" />
                <UI.Progress id="uk-progress" value={66} />
                <UI.Separator id="uk-separator" />
                <UI.Skeleton id="uk-skeleton" />
                <UI.Spinner id="uk-spinner" />
                <UI.Direction id="uk-direction" dir="ltr"><UI.Label id="uk-label">Label</UI.Label></UI.Direction>
              </row>
              <row gap={8}>
                <UI.Field id="uk-field" label="Input Field">
                  <UI.InputGroup id="uk-inputgroup" prefix="$" suffix=".00">
                    <UI.Input id="uk-input" value="100" placeholder="Amount" />
                  </UI.InputGroup>
                </UI.Field>
                <UI.Textarea id="uk-textarea" value="Notes" />
                <UI.RadioGroup id="uk-radiogroup" options={[{ value: "a", label: "Opt A" }, { value: "b", label: "Opt B" }]} value={selected()} onValueChange={setSelected} />
                <UI.Slider id="uk-slider" value={sliderVal()} onValueChange={setSliderVal} />
                <UI.NativeSelect id="uk-nativeselect" options={[{ value: "a", label: "Opt A" }]} value={selected()} onValueChange={setSelected} />
                <UI.InputOTP id="uk-inputotp" length={4} value="1234" />
                <UI.Questionnaire id="uk-questionnaire" title="Survey" questions={[{ id: "q1", prompt: "Ready?" }]} />
              </row>
            </UI.Card>
          </column>
        </Show>

        <Show when={section() === "overlays"}>
          <column id="showcase-overlays-panel" gap={8}>
            <UI.Tabs
              id="uk-tabs"
              value="t1"
              items={[
                { value: "t1", label: "Collections", content: <UI.Collapsible id="uk-collapsible" title="More" open={true}><UI.Accordion id="uk-accordion" items={[{ value: "1", title: "One", content: "Content 1" }]} /></UI.Collapsible> },
                { value: "t2", label: "Navigation", content: <UI.NavigationMenu id="uk-nav" items={[{ label: "Docs", href: "/docs" }]} /> },
              ]}
            />
            <row gap={8}>
              <UI.Select id="uk-select" options={[{ value: "a", label: "Alpha" }, { value: "b", label: "Beta" }]} value={selected()} onValueChange={setSelected} />
              <UI.Combobox id="uk-combobox" options={[{ value: "a", label: "Alpha" }]} value={selected()} onValueChange={setSelected} />
              <UI.Command id="uk-command" items={[{ label: "Run Check" }]} />
              <UI.Menubar id="uk-menubar" menus={[{ label: "File" }]} />
            </row>
            <row gap={8}>
              <UI.Sidebar id="uk-sidebar"><UI.Label>Side</UI.Label></UI.Sidebar>
              <UI.Carousel id="uk-carousel" items={[<UI.Label>Slide 1</UI.Label>]} />
              <UI.Resizable id="uk-resizable" left={<UI.Label>L</UI.Label>} right={<UI.Label>R</UI.Label>} />
            </row>
            <UI.Table id="uk-table" columns={[{ key: "k", header: "Key" }]} rows={[{ k: "row1" }]} />
            <UI.DataTable id="uk-datatable" columns={[{ key: "k", header: "Data" }]} rows={[{ id: "d1", k: "val1" }]} />
            <row gap={8}>
              <UI.Calendar id="uk-calendar" selectedDay={4} />
              <UI.DatePicker id="uk-datepicker" value={4} />
              <UI.Pagination id="uk-pagination" page={page()} totalPages={3} onPageChange={setPage} />
              <UI.Chart id="uk-chart" title="Frames" series={[{ label: "t", value: 12 }]} />
            </row>
            <row gap={8}>
              <UI.Bubble id="uk-bubble">Hello</UI.Bubble>
              <UI.CodeBlock id="uk-codeblock">{"const x = 1;"}</UI.CodeBlock>
              <UI.Trace id="uk-trace" spans={[{ id: "s1", name: "render", status: "ok" }]} />
              <UI.Message id="uk-message" role="assistant">Done</UI.Message>
              <UI.MessageScroller id="uk-msgscroller"><UI.Attachment id="uk-attachment" name="log.json" /></UI.MessageScroller>
            </row>
            <UI.Popover id="uk-popover" open={false} trigger={<UI.Button size="sm">Pop</UI.Button>}><UI.Label>P</UI.Label></UI.Popover>
            <UI.Tooltip id="uk-tooltip" open={false} content="Tip"><UI.Button size="sm">Hover</UI.Button></UI.Tooltip>
            <UI.DropdownMenu id="uk-dropdown" open={false} items={[]} trigger={<UI.Button size="sm">Menu</UI.Button>} />
            <UI.ContextMenu id="uk-contextmenu" open={false} items={[]} trigger={<UI.Button size="sm">Ctx</UI.Button>} />
            <UI.HoverCard id="uk-hovercard" open={false} trigger={<UI.Button size="sm">HC</UI.Button>}><UI.Label>H</UI.Label></UI.HoverCard>
            <UI.AlertDialog id="uk-alertdialog" open={false} title="Alert"><UI.Label>A</UI.Label></UI.AlertDialog>
            <UI.Sheet id="uk-sheet" open={false}><UI.Label>S</UI.Label></UI.Sheet>
            <UI.Drawer id="uk-drawer" open={false}><UI.Label>D</UI.Label></UI.Drawer>
            <UI.Toast id="uk-toast" open={false} title="T" />
          </column>
        </Show>

        <column
          id="p0-surface-card"
          gap={8}
          padding={14}
          radius={6}
          borderWidth={1}
          borderColor={themes.dark.border}
          gradient={{ angle: 135, colors: ["#272926", "#313C34"] }}
          boxShadow={{ color: "rgba(0,0,0,0.45)", offsetY: 6, blurRadius: 16 }}
        >
          <row gap={8} align="center">
            <label fontSize={14} fontWeight="semibold">Cavetto Rendering P0 · Motion M0 · Focus P2</label>
            <UI.Button
              id="m0-toggle-btn"
              size="sm"
              tabIndex={0}
              onClick={() => {
                const next = !springExpanded();
                setSpringExpanded(next);
                const boxNode = findById(getRoot(), "m0-spring-box");
                if (boxNode) {
                  emitAnimation(
                    boxNode,
                    "spring-w",
                    "width",
                    next ? 140 : 340,
                    next ? 340 : 140,
                    0,
                    "spring",
                    "start",
                    { stiffness: 220, damping: 18, mass: 1 }
                  );
                }
              }}
            >
              {springExpanded() ? "Collapse Spring Bar" : "Expand Spring Bar"}
            </UI.Button>
          </row>
          <panel
            id="m0-spring-box"
            width={140}
            height={14}
            radius={4}
            background={themes.dark.primary}
          />
          <custom_paint
            id="p0-vector-canvas"
            width={420}
            height={78}
            paintCommands={[
              { kind: "rect", x: 0, y: 0, w: 420, h: 78, color: { r: 0.12, g: 0.13, b: 0.12, a: 1.0 }, radius: 4 },
              { kind: "line", x1: 14, y1: 60, x2: 406, y2: 60, width: 1.5, color: { r: 0.27, g: 0.28, b: 0.25, a: 1.0 } },
              {
                kind: "path",
                fill: false,
                stroke_width: 2.5,
                color: { r: 0.51, g: 0.616, b: 0.537, a: 1.0 },
                ops: [
                  { op: "move_to", x: 18, y: 56 },
                  { op: "curve_to", x: 180, y: 24, cx: 95, cy: 12 },
                  { op: "curve_to", x: 396, y: 18, cx: 280, cy: 52 },
                ],
              },
              { kind: "text", x: 16, y: 12, text: "Vector Path + Text Rendering (P0)", size: 12, color: { r: 0.957, g: 0.945, b: 0.918, a: 1.0 } },
            ]}
          />
        </column>

        <UI.Dialog
          id="showcase-dialog"
          open={dialogOpen()}
          onOpenChange={setDialogOpen}
          title="UI Kit WASM Dialog"
          description="Verified inside Chrome gpui_web WebGL2"
        >
          <UI.Button id="showcase-close-dialog-btn" size="sm" onClick={() => setDialogOpen(false)}>Close Showcase Dialog</UI.Button>
        </UI.Dialog>
      </column>
    </UI.ScrollArea>
  );
}

// Spec: docs/ui-kit/README.md (CON-UI-KIT, CTR-UIK-ARCH-0.1, CTR-UIK-ADAPT-0.1)
import { createSignal, For, Show } from "solid-js";
import { themes, motion } from "../../packages/ui-kit/tokens.js";
import {
  Button,
  ButtonGroup,
  Badge,
  Card,
  Alert,
  AspectRatio,
  Avatar,
  Breadcrumb,
  Empty,
  Item,
  Kbd,
  Marker,
  Progress,
  Separator,
  Skeleton,
  Spinner,
  Typography,
  Direction,
  Label,
  Field,
  Input,
  Textarea,
  InputGroup,
  Checkbox,
  Switch,
  RadioGroup,
  Slider,
  Toggle,
  ToggleGroup,
  NativeSelect,
  InputOTP,
  Questionnaire,
  Dialog,
  AlertDialog,
  Popover,
  Tooltip,
  DropdownMenu,
  ContextMenu,
  HoverCard,
  Sheet,
  Drawer,
  Toast,
  Accordion,
  Collapsible,
  Tabs,
  Select,
  Combobox,
  Command,
  Menubar,
  NavigationMenu,
  ScrollArea,
  Sidebar,
  Carousel,
  Resizable,
  Table,
  DataTable,
  Calendar,
  DatePicker,
  Pagination,
  Chart,
  Bubble,
  CodeBlock,
  Trace,
  Message,
  MessageScroller,
  Attachment,
  TitleBar,
  Toolbar,
  SplitPane,
  StatusBar,
  TreeView,
  SafeArea,
  TopBar,
  BottomTabBar,
  ActionSheet,
  BottomSheet,
  Animated,
  Transition,
  AnimatedPresence,
  SharedElement,
  MotionGroup,
} from "../../packages/ui-kit/solid/index.js";
import { emitMotion, emitSharedTransition, findById, getRoot } from "../../shared/scene.js";

const SAMPLE_AVATAR_PNG =
  "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAACAAAAAgCAYAAABzenr0AAAAwklEQVR4nGNU11T7zzCAgGkgLR91AAMDAwMLOZqiS5Kxii/tmUuyWYzEJkJcluICxDqGqCgg1XJS9BB0ADmWk6IXrwMosZxYM3A6gBqWE2MWVgdQ03JCZg69cqAoJBGvfN+a+SSZhxECtAh+fGYPeBSMOmDUARgOIKdKJRZgM5vkcoDUfE4IDL4oYGCgTTTgMhNnCFDTEfjMwhsF1HAEITMIpgFKHEGMXqISITmOIFYP0a1iZDAgzXJagcFZDowoBwAAiFo38KLC+2EAAAAASUVORK5CYII=";

function MessageStreamExample() {
  const [messages, setMessages] = createSignal(Array.from({ length: 8 }, (_, index) => index + 1));
  const [chunks, setChunks] = createSignal<Readonly<Record<number, number>>>({});
  const grow = (message: number) => {
    setChunks((counts) => ({ ...counts, [message]: (counts[message] ?? 0) + 1 }));
  };

  return (
    <Card title="Streaming messages">
      <row gap={8}>
        <Button id="showcase-stream-append" onClick={() => setMessages((ids) => [...ids, ids.length + 1])}>
          Append message
        </Button>
        <Button id="showcase-stream-grow-latest" onClick={() => grow(messages().length)}>
          Add to latest
        </Button>
        <Button id="showcase-stream-grow-first" onClick={() => grow(1)}>Add to first</Button>
      </row>
      <MessageScroller id="showcase-msgscroller" height={220} width="100%">
        <For each={messages()}>{(id: number) => (
          <Message id={`showcase-stream-message-${id}`} author={`Message ${id}`}>
            <label>Transcript entry {id}</label>
            <For each={Array.from({ length: chunks()[id] ?? 0 }, (_, index) => index + 1)}>
              {(part: number) => <label>Additional line {part}</label>}
            </For>
          </Message>
        )}</For>
      </MessageScroller>
    </Card>
  );
}

export function UIKitShowcaseApp() {
  const [section, setSection] = createSignal("base");
  const [sliderVal, setSliderVal] = createSignal(65);
  const [checked, setChecked] = createSignal(true);
  const [switched, setSwitched] = createSignal(true);
  const [radio, setRadio] = createSignal("compact");
  const [pressed, setPressed] = createSignal(true);
  const [toggleMode, setToggleMode] = createSignal("grid");
  const [nativeSel, setNativeSel] = createSignal("native");
  const [inputTxt, setInputTxt] = createSignal("Cavetto");
  const [textareaTxt, setTextareaTxt] = createSignal("Cross-platform scene tree");
  const [otpVal, setOtpVal] = createSignal("842910");
  const [colTab, setColTab] = createSignal("a");
  const [commandOpen, setCommandOpen] = createSignal(false);
  const [selVal, setSelVal] = createSignal("s1");
  const [comboVal, setComboVal] = createSignal("c1");
  const [carouselIdx, setCarouselIdx] = createSignal(0);
  const [page, setPage] = createSignal(1);
  const today = new Date();
  const [date, setDate] = createSignal({
    year: today.getFullYear(), month: today.getMonth() + 1, day: today.getDate(),
  });
  const [month, setMonth] = createSignal({ year: today.getFullYear(), month: today.getMonth() + 1 });
  const [attachedFile, setAttachedFile] = createSignal("theme-tokens.json");

  // Overlays state (all 10 interactive)
  const [dialogOpen, setDialogOpen] = createSignal(false);
  const [alertOpen, setAlertOpen] = createSignal(false);
  const [popoverOpen, setPopoverOpen] = createSignal(false);
  const [tooltipOpen, setTooltipOpen] = createSignal(false);
  const [hoverOpen, setHoverOpen] = createSignal(false);
  const [dropdownOpen, setDropdownOpen] = createSignal(false);
  const [contextOpen, setContextOpen] = createSignal(false);
  const [sheetOpen, setSheetOpen] = createSignal(false);
  const [drawerOpen, setDrawerOpen] = createSignal(false);
  const [toastOpen, setToastOpen] = createSignal(false);
  const [lastOverlayEvent, setLastOverlayEvent] = createSignal("none");

  // Desktop & Mobile companions state
  const [activeTool, setActiveTool] = createSignal("inspect");
  const [splitRatio, setSplitRatio] = createSignal(0.45);
  const [treeExpanded, setTreeExpanded] = createSignal(["src"]);
  const [treeSelected, setTreeSelected] = createSignal("renderer");
  const [mobileTab, setMobileTab] = createSignal("home");
  const [actionSheetOpen, setActionSheetOpen] = createSignal(false);
  const [bottomSheetOpen, setBottomSheetOpen] = createSignal(false);

  // Motion Lab state
  const [springWide, setSpringWide] = createSignal(false);
  const [animatedWide, setAnimatedWide] = createSignal(false);
  const [transitionShown, setTransitionShown] = createSignal(true);
  const [presenceShown, setPresenceShown] = createSignal(true);
  const [sharedExpanded, setSharedExpanded] = createSignal(false);
  const [tweenState, setTweenState] = createSignal("idle");
  const [rotatedClicks, setRotatedClicks] = createSignal(0);
  const [stageMissClicks, setStageMissClicks] = createSignal(0);
  const [blurRadius, setBlurRadius] = createSignal<0 | 6 | 65>(6);
  const blurLabel = () => blurRadius() === 65 ? "Request 65" : blurRadius() ? "Blur 6" : "Sharp";
  const [colorsSwapped, setColorsSwapped] = createSignal(false);

  // A live proxy needs two mounted participants. Keep both layout
  // endpoints available until completion, including on a rapid reversal.
  const moveHero = () => {
    const expanded = sharedExpanded();
    emitSharedTransition({
      sharedId: "showcase-hero",
      sessionId: "showcase-hero-transition",
      sourceElementId: expanded ? "hero-detail" : "hero-thumb",
      targetElementId: expanded ? "hero-thumb" : "hero-detail",
    });
    setSharedExpanded(!expanded);
  };

  const runTweenAction = (op: string) => {
    const node = findById(getRoot(), "showcase-tween-box");
    if (!node) return;
    setTweenState(op);
    emitMotion(node, {
      trackId: "showcase-tween-width",
      elementId: "showcase-tween-box",
      channel: "width",
      from: 110,
      to: 260,
      durationMs: 1200,
      easing: "linear",
      actionOp: op,
    });
  };

  return (
    <column id="uikit-showcase-root" padding={14} gap={10} width="100%" height="100%"
      background={themes.dark.background} color={themes.dark.foreground}>
      <TitleBar
        id="showcase-shell-titlebar"
        title="Cavetto UI Kit"
        subtitle="Interactive components · Rune"
      >
        <Badge id="showcase-count-badge" variant="secondary">{section()}</Badge>
      </TitleBar>

      <column id="showcase-nav-row" gap={6}>
        <row gap={6} align="center">
          <Button id="tab-base-btn" variant={section() === "base" ? "default" : "outline"} size="sm" onClick={() => setSection("base")}>Base</Button>
          <Button id="tab-collections-btn" variant={section() === "collections" ? "default" : "outline"} size="sm" onClick={() => setSection("collections")}>Data</Button>
          <Button id="tab-overlays-btn" variant={section() === "overlays" ? "default" : "outline"} size="sm" onClick={() => setSection("overlays")}>Overlays (10)</Button>
        </row>
        <row gap={6} align="center">
          <Button id="tab-desktop-btn" variant={section() === "desktop" ? "default" : "outline"} size="sm" onClick={() => setSection("desktop")}>Desktop</Button>
          <Button id="tab-motion-btn" variant={section() === "motion" ? "default" : "outline"} size="sm" onClick={() => setSection("motion")}>Motion</Button>
          <Button id="tab-compositor-btn" variant={section() === "compositor" ? "default" : "outline"} size="sm" onClick={() => setSection("compositor")}>Compositor</Button>
        </row>
      </column>

      <scroll id="showcase-scroll-body" flex={1} width="100%">
        <column gap={10} padding={[4, 4, 8, 4]}>
          <Show when={section() === "base"}>
            <column id="showcase-base-panel" gap={10}>
              <Card id="showcase-base-card" title="Base Primitives (18)" description="Avatar (PNG + fallback), Slider, Spinner, Skeleton, Badges & Surfaces">
                <row gap={10} align="center">
                  <Avatar id="showcase-avatar-img" src={SAMPLE_AVATAR_PNG} alt="Cavetto Avatar" size={40} />
                  <Avatar id="showcase-avatar-fallback" fallback="CV" size={36} />
                  <Badge id="showcase-badge-default">Sage Token</Badge>
                  <Badge id="showcase-badge-destructive" variant="destructive">Alert Token</Badge>
                  <Marker id="showcase-marker" />
                  <Kbd id="showcase-kbd">Ctrl+K</Kbd>
                  <Spinner id="showcase-spinner" label="Live Pulse" />
                  <Skeleton id="showcase-skeleton" width={120} height={16} />
                </row>
                <row gap={8} align="center">
                  <ButtonGroup id="showcase-btn-group" name="Progress controls">
                    <Button id="showcase-btn-primary" onClick={() => setSliderVal((v) => Math.min(100, v + 5))}>Add 5%</Button>
                    <Button id="showcase-btn-secondary" variant="secondary" onClick={() => setSliderVal((v) => Math.max(0, v - 5))}>Subtract 5%</Button>
                    <Button id="showcase-btn-outline" variant="outline" onClick={() => setSliderVal(65)}>Reset to 65%</Button>
                    <Button id="showcase-btn-destructive" variant="destructive" onClick={() => setSliderVal(0)}>Clear</Button>
                  </ButtonGroup>
                  <AspectRatio id="showcase-aspect" width={120} ratio={2}>
                    <panel background={themes.dark.secondary} padding={6}><label fontSize={11}>2:1 Ratio</label></panel>
                  </AspectRatio>
                </row>
                <Breadcrumb id="showcase-breadcrumb" items={[{ label: "Cavetto" }, { label: "UI Kit" }, { label: "Components" }]} />
                <Alert id="showcase-alert" title="Progress controls">Use the buttons above or drag the slider below.</Alert>
                <row gap={8} align="center">
                  <Typography id="showcase-typography" variant="h3">Progress: {sliderVal()}%</Typography>
                  <Progress id="showcase-progress" name="Progress" value={sliderVal()} width={180} />
                </row>
                <Separator id="showcase-separator" />
                <Direction id="showcase-direction" dir="row">
                  <Item id="showcase-item" label="Item Entry" />
                  <Empty id="showcase-empty" title="Empty Slot" description="Nominal state" />
                </Direction>
              </Card>

              <Card id="showcase-inputs-card" title="Form Inputs (14)" description="Visual Slider track/thumb, Checkbox, Switch, RadioGroup, OTP, Textarea">
                <Questionnaire id="showcase-questionnaire" title="Interactive Form Controls">
                  <Field id="showcase-field" label="Project Name" description="Single-line input + InputGroup">
                    <InputGroup id="showcase-input-group" prefix="@" suffix=".ui">
                      <Input id="showcase-input" name="Project Name" value={inputTxt()} onInput={setInputTxt} />
                    </InputGroup>
                  </Field>
                  <Label id="showcase-label">Notes & Multiline Textarea</Label>
                  <Textarea id="showcase-textarea" name="Notes & Multiline Textarea" value={textareaTxt()} height={64} onInput={setTextareaTxt} />
                  <row gap={12} align="center">
                    <Checkbox id="showcase-checkbox" label="Include notes" checked={checked()} onCheckedChange={setChecked} />
                    <Switch id="showcase-switch" label="Strict Mode" checked={switched()} onCheckedChange={setSwitched} />
                    <Toggle id="showcase-toggle" pressed={pressed()} onPressedChange={setPressed}>Pinned</Toggle>
                    <ToggleGroup id="showcase-toggle-group" name="View mode" items={[{ value: "grid", label: "Grid" }, { value: "list", label: "List" }]} value={toggleMode()} onValueChange={setToggleMode} />
                  </row>
                  <row gap={12} align="center">
                    <Slider id="showcase-slider" name="Progress" value={sliderVal()} min={0} max={100} step={5} onValueChange={setSliderVal} />
                    <InputOTP id="showcase-otp" value={otpVal()} onChange={setOtpVal} />
                  </row>
                  <row gap={14} align="center">
                    <RadioGroup id="showcase-radio" name="Preview density" options={[{ value: "compact", label: "Compact" }, { value: "expanded", label: "Expanded" }]} value={radio()} onValueChange={setRadio} />
                    <NativeSelect id="showcase-native-select" name="Preview platform" options={[{ value: "native", label: "Native" }, { value: "web", label: "Web Preview" }]} value={nativeSel()} onValueChange={setNativeSel} />
                  </row>
                  <label id="showcase-form-preview" fontSize={12}>
                    {`Preview · ${nativeSel()} · ${radio()}${checked() ? " · " + textareaTxt() : ""}`}
                  </label>
                </Questionnaire>
              </Card>
            </column>
          </Show>

          <Show when={section() === "collections"}>
            <column id="showcase-collections-panel" gap={10}>
              <Card id="showcase-collections-card" title="Collections & Navigation (10)" description="Menubar, NavigationMenu, Tabs, Accordion, Collapsible, Select, Combobox, Command, Sidebar, ScrollArea">
                <row gap={8} align="center">
                  <Menubar id="showcase-menubar" name="Page commands" menus={[
                    { label: "First page", onSelect: () => setPage(1) },
                    { label: "Last page", onSelect: () => setPage(5) },
                  ]} />
                  <NavigationMenu id="showcase-navmenu" name="Component sections" items={[
                    { label: "Inputs", href: "base" }, { label: "Motion", href: "motion" },
                  ]} onNavigate={(href) => setSection(href === "motion" ? "motion" : "base")} />
                </row>
                <row gap={10}>
                  <Sidebar id="showcase-sidebar" width={160}>
                    <label fontWeight="semibold">Sidebar Nav</label>
                    <Collapsible id="showcase-collapsible" title="Advanced">{<label fontSize={11}>Collapsible Body</label>}</Collapsible>
                    <Accordion id="showcase-accordion" defaultValue="a1" items={[{ value: "a1", title: "Spec Section", content: "Typography and color" }]} />
                  </Sidebar>
                  <column flex={1} gap={8}>
                    <Tabs id="showcase-tabs" name="Example panels" value={colTab()} onValueChange={setColTab} items={[{ value: "a", label: "Tab Alpha", content: <label>Alpha Panel</label> }, { value: "b", label: "Tab Beta", content: <label>Beta Panel</label> }]} />
                    <row gap={8}>
                      {/* Name the groups so each trigger announces its current option. */}
                      <column role="group" name="List selection">
                        <Select id="showcase-select" value={selVal()} onValueChange={setSelVal}
                          options={[{ value: "s1", label: "Option S1" }, { value: "s2", label: "Option S2" }]} />
                      </column>
                      <column role="group" name="Combo selection">
                        <Combobox id="showcase-combobox" value={comboVal()} onValueChange={setComboVal}
                          options={[{ value: "c1", label: "Combo One" }, { value: "c2", label: "Combo Two" }]} />
                      </column>
                    </row>
                    <Button id="showcase-command-trigger" onClick={() => setCommandOpen(true)}>Search commands</Button>
                    <Sheet id="showcase-command-panel" name="Search commands" anchorRef="showcase-command-trigger"
                      open={commandOpen()} onOpenChange={setCommandOpen}>
                      <Command id="showcase-command" autoFocus onCancel={() => setCommandOpen(false)} items={[
                        { label: "Show Alpha", onSelect: () => { setColTab("a"); setCommandOpen(false); } },
                        { label: "Show Beta", onSelect: () => { setColTab("b"); setCommandOpen(false); } },
                      ]} />
                    </Sheet>
                    <ScrollArea id="showcase-scrollarea" height={56}>
                      <column gap={6}>
                        <label>First row</label>
                        <label>Second row</label>
                        <label>Third row</label>
                        <label>Last row</label>
                      </column>
                    </ScrollArea>
                  </column>
                </row>
              </Card>

              <Card id="showcase-data-card" title="Data & Content (14)" description="Table, DataTable (virtual_list), Carousel, Resizable, Calendar, DatePicker, Pagination, Chart, Messages">
                <row gap={8}>
                  <Carousel id="showcase-carousel" index={carouselIdx()} onIndexChange={setCarouselIdx} items={[<label>Slide 1</label>, <label>Slide 2</label>]} />
                  <Resizable id="showcase-resizable" left={<label>Left Pane</label>} right={<label>Right Pane</label>} />
                </row>
                <Table id="showcase-table" name="Current selections" columns={[{ key: "k", header: "Key" }, { key: "v", header: "Selection" }]} rows={[
                  { k: "List", v: selVal() }, { k: "Combo", v: comboVal() },
                ]} />
                <DataTable id="showcase-datatable" name="Components" columns={[{ key: "id", header: "ID" }, { key: "comp", header: "Component" }]} rows={[{ id: "1", comp: "VirtualList" }, { id: "2", comp: "CustomPaint" }]} />
                <row gap={8} align="center">
                  <Calendar id="showcase-calendar" year={month().year} month={month().month}
                    onMonthChange={(year, month) => setMonth({ year, month })}
                    date={date()} onDateChange={setDate} />
                  <DatePicker id="showcase-datepicker" date={date()} onDateChange={(next) => {
                    setMonth({ year: next.year, month: next.month });
                    setDate(next);
                  }} />
                  <Pagination id="showcase-pagination" page={page()} totalPages={5} onPageChange={setPage} />
                </row>
                <Chart id="showcase-chart" values={[28, 64, 48, 88, 72]} />
                <row gap={8}>
                  <Message id="showcase-message" author="Calendar" text={`Selected ${date().year}/${date().month}/${date().day}`} />
                  <Bubble id="showcase-bubble" text={`Page ${page()} of 5`} />
                  <CodeBlock id="showcase-codeblock" code="cavetto-dev capture --out proof.png" />
                  <Trace id="showcase-trace" spans={[{ name: "Tab", status: colTab() }]} />
                  <Attachment id="showcase-attachment" label="Switch example" fileName={attachedFile()} onPick={() => setAttachedFile((name) =>
                    name === "theme-tokens.json" ? "layout.json" : "theme-tokens.json"
                  )} />
                </row>
              </Card>
              <MessageStreamExample />
            </column>
          </Show>

          <Show when={section() === "overlays"}>
            <column id="showcase-overlays-panel" gap={10}>
              <Card title="Overlays">
                <label id="showcase-overlay-result">{lastOverlayEvent()}</label>
                <row gap={8} align="center">
                  <Button id="showcase-open-dialog-btn" onClick={() => setDialogOpen(true)}>Dialog</Button>
                  <Button id="showcase-open-alert-btn" variant="destructive" onClick={() => setAlertOpen(true)}>AlertDialog</Button>
                  <Button id="showcase-open-popover-btn" variant="secondary" onClick={() => setPopoverOpen((v) => !v)}>Popover</Button>
                  <Button id="showcase-open-tooltip-btn" variant="outline" onClick={() => setTooltipOpen((v) => !v)}>Tooltip</Button>
                  <Button id="showcase-open-hovercard-btn" variant="outline" onClick={() => setHoverOpen((v) => !v)}>HoverCard</Button>
                </row>
                <row gap={8} align="center">
                  <Button id="showcase-open-dropdown-btn" variant="secondary" onClick={() => setDropdownOpen((v) => !v)}>DropdownMenu</Button>
                  <Button id="showcase-open-contextmenu-btn" variant="outline" expanded={contextOpen()}
                    description="Click, right-click or press Shift+F10 to choose an input preview."
                    onClick={() => setContextOpen((v) => !v)}
                    onContextMenu={() => setContextOpen(true)}>ContextMenu</Button>
                  <Button id="showcase-open-sheet-btn" onClick={() => setSheetOpen(true)}>Sheet</Button>
                  <Button id="showcase-open-drawer-btn" variant="secondary" onClick={() => setDrawerOpen(true)}>Drawer</Button>
                  <Button id="showcase-open-toast-btn" variant="outline" onClick={() => setToastOpen((v) => !v)}>Toast</Button>
                </row>
              </Card>

              <Dialog id="showcase-dialog" open={dialogOpen()} title="UI Kit Modal Dialog" description="Focus trapped, Esc or Close dismisses" onOpenChange={(o: boolean) => { setDialogOpen(o); setLastOverlayEvent(`dialog:${o}`); }}>
                <Button id="showcase-close-dialog-btn" onClick={() => { setDialogOpen(false); setLastOverlayEvent("dialog:closed"); }}>Close Dialog</Button>
              </Dialog>
              <AlertDialog id="showcase-alert-dialog" open={alertOpen()} title="Clear the text field?" description="This clears the single-line input on the Base page." onOpenChange={(o: boolean) => { setAlertOpen(o); setLastOverlayEvent(`alert:${o}`); }}>
                <row gap={8}>
                  <Button id="showcase-alert-confirm-btn" variant="destructive" onClick={() => { setInputTxt(""); setAlertOpen(false); setLastOverlayEvent("Text field cleared"); }}>Clear field</Button>
                  <Button id="showcase-alert-cancel-btn" variant="outline" onClick={() => { setAlertOpen(false); setLastOverlayEvent("alert:cancelled"); }}>Cancel</Button>
                </row>
              </AlertDialog>
              <Popover id="showcase-popover" open={popoverOpen()} anchorRef="showcase-open-popover-btn" onOpenChange={setPopoverOpen}>
                <column gap={6}>
                  <label>Anchored Popover Content</label>
                  <Button id="showcase-close-popover-btn" size="sm" onClick={() => setPopoverOpen(false)}>Done</Button>
                </column>
              </Popover>
              <Tooltip id="showcase-tooltip" open={tooltipOpen()} anchorRef="showcase-open-tooltip-btn" content="Anchored tooltip" onOpenChange={setTooltipOpen} />
              <HoverCard id="showcase-hovercard" open={hoverOpen()} anchorRef="showcase-open-hovercard-btn" onOpenChange={setHoverOpen}>
                <column gap={4}>
                  <label fontWeight="semibold">Cavetto Runtime Card</label>
                  <Button id="showcase-close-hovercard-btn" size="sm" onClick={() => setHoverOpen(false)}>Close Card</Button>
                </column>
              </HoverCard>
              <DropdownMenu id="showcase-dropdown" open={dropdownOpen()} anchorRef="showcase-open-dropdown-btn" onOpenChange={setDropdownOpen} items={[
                { id: "showcase-dropdown-inspect", label: "Select Inspect", onSelect: () => { setActiveTool("inspect"); setLastOverlayEvent("Inspect selected"); } },
                { id: "showcase-dropdown-measure", label: "Select Measure", onSelect: () => { setActiveTool("measure"); setLastOverlayEvent("Measure selected"); } },
              ]} />
              <ContextMenu id="showcase-contextmenu" open={contextOpen()} anchorRef="showcase-open-contextmenu-btn" onOpenChange={setContextOpen} items={[
                { id: "showcase-context-expand", label: "Expand input preview", onSelect: () => { setRadio("expanded"); setLastOverlayEvent("Preview expanded"); } },
                { id: "showcase-context-compact", label: "Compact input preview", onSelect: () => { setRadio("compact"); setLastOverlayEvent("Preview compact"); } },
              ]} />
              <Sheet id="showcase-sheet" open={sheetOpen()} onOpenChange={setSheetOpen}>
                <column gap={8} padding={8}>
                  <label fontWeight="semibold">Inspector Sheet Surface</label>
                  <Button id="showcase-close-sheet-btn" onClick={() => setSheetOpen(false)}>Close Sheet</Button>
                </column>
              </Sheet>
              <Drawer id="showcase-drawer" open={drawerOpen()} onOpenChange={setDrawerOpen}>
                <column gap={8} padding={8}>
                  <label fontWeight="semibold">Navigation Drawer Surface</label>
                  <Button id="showcase-close-drawer-btn" onClick={() => setDrawerOpen(false)}>Close Drawer</Button>
                </column>
              </Drawer>
              <Toast id="showcase-toast" open={toastOpen()} title="Notification" description="You can keep using the page." action={<Button id="showcase-close-toast-btn" size="sm" onClick={() => setToastOpen(false)}>Dismiss</Button>} />
            </column>
          </Show>

          <Show when={section() === "desktop"}>
            <column id="showcase-desktop-mobile-panel" gap={10}>
              <Card id="showcase-desktop-card" title="Desktop Companion Components (5)" description={`Tool: ${activeTool()} | Split: ${splitRatio()} | Node: ${treeSelected()}`}>
                <Toolbar
                  id="showcase-toolbar" name="Inspection tools"
                  items={[
                    { id: "tool-inspect-btn", label: "Inspect", active: activeTool() === "inspect", onSelect: () => setActiveTool("inspect") },
                    { id: "tool-measure-btn", label: "Measure", active: activeTool() === "measure", onSelect: () => setActiveTool("measure") },
                    { id: "tool-capture-btn", label: "Capture", active: activeTool() === "capture", onSelect: () => setActiveTool("capture") },
                  ]}
                />
                <SplitPane
                  id="showcase-splitpane"
                  ratio={splitRatio()}
                  onRatioChange={setSplitRatio}
                  height={150}
                  left={
                    <TreeView
                      id="showcase-treeview" name="Project files"
                      items={[
                        { id: "src", label: "crates/", children: [{ id: "renderer", label: "renderer.rs" }, { id: "host_state", label: "host_state.rs" }] },
                        { id: "docs", label: "docs/" },
                      ]}
                      expandedIds={treeExpanded()}
                      selectedId={treeSelected()}
                      onSelect={setTreeSelected}
                      onToggle={(nid: string) => setTreeExpanded((prev) => prev.includes(nid) ? prev.filter((x) => x !== nid) : [...prev, nid])}
                    />
                  }
                  right={
                    <column gap={6}>
                      <label fontWeight="semibold">{`Details for ${treeSelected()}`}</label>
                      <label fontSize={12} color={themes.dark.mutedForeground}>{`Left pane ${Math.round(splitRatio() * 100)}%`}</label>
                    </column>
                  }
                />
              </Card>

              <Card id="showcase-mobile-card" title="Mobile Companion Components (5)" description="Open a tab, then use Back to return home.">
                <SafeArea id="showcase-safearea" name="Mobile preview" top={10} bottom={10} left={10} right={10}>
                  <TopBar id="showcase-topbar" title="Mobile Workspace" canGoBack={mobileTab() !== "home"} onBack={() => setMobileTab("home")}>
                    <label id="showcase-mobile-page">{mobileTab()}</label>
                  </TopBar>
                  <row gap={8} padding={[6, 0, 6, 0]}>
                    <Button id="showcase-open-actionsheet-btn" variant="secondary" onClick={() => setActionSheetOpen(true)}>Open ActionSheet</Button>
                    <Button id="showcase-open-bottomsheet-btn" onClick={() => setBottomSheetOpen(true)}>Open BottomSheet</Button>
                  </row>
                  <BottomTabBar
                    id="showcase-bottomtabbar"
                    activeId={mobileTab()}
                    onChange={setMobileTab}
                    items={[
                      { id: "home", label: "Home" },
                      { id: "feed", label: "Feed", badge: 3 },
                      { id: "profile", label: "Profile" },
                    ]}
                  />
                </SafeArea>
              </Card>

              <ActionSheet
                id="showcase-actionsheet"
                open={actionSheetOpen()}
                title="Go to a tab"
                description="Choose a destination in the mobile preview."
                onOpenChange={setActionSheetOpen}
                actions={[
                  { id: "showcase-actionsheet-profile", label: "Profile", onSelect: () => setMobileTab("profile") },
                  { id: "showcase-actionsheet-feed", label: "Feed", onSelect: () => setMobileTab("feed") },
                ]}
              />
              <BottomSheet id="showcase-bottomsheet" open={bottomSheetOpen()} title="Preview details" description="Current mobile and desktop selections" onOpenChange={setBottomSheetOpen}>
                <label id="showcase-preview-details">{`${mobileTab()} · ${activeTool()} · ${treeSelected()}`}</label>
              </BottomSheet>
            </column>
          </Show>

          <Show when={section() === "motion"}>
            <column id="showcase-motion-panel" gap={10}>
              <panel
                id="p0-surface-card"
                padding={12}
                radius={8}
                gradient={{ angle: 135, from: { color: "#272926", percentage: 0 }, to: { color: "#1F2622", percentage: 1 } }}
                borderColor="#829D89"
                borderWidth={1}
                boxShadow={[{ color: "#00000088", offsetX: 0, offsetY: 6, blurRadius: 16, spreadRadius: 0 }]}
                gap={8}
              >
                <label fontSize={14} fontWeight="bold" textRenderingMode="subpixel">
                  Motion and drawing
                </label>

                <row gap={8} align="center">
                  <Button id="showcase-animated-toggle-btn" onClick={() => setAnimatedWide((w) => !w)}>
                    Toggle Animated ({animatedWide() ? "240px" : "120px"})
                  </Button>
                  <Button
                    id="m0-spring-toggle-btn"
                    variant="secondary"
                    onClick={() => {
                      const next = !springWide();
                      setSpringWide(next);
                      const box = findById(getRoot(), "m0-spring-box");
                      if (box) {
                        emitMotion(box, {
                          trackId: "spring-width",
                          elementId: "m0-spring-box",
                          channel: "width",
                          from: next ? 96 : 220,
                          to: next ? 220 : 96,
                          spring: motion.spring.bouncy,
                        });
                      }
                    }}
                  >
                    Retarget Spring
                  </Button>
                  <Button id="showcase-transition-toggle-btn" variant="outline" onClick={() => setTransitionShown((s) => !s)}>
                    Transition: {transitionShown() ? "Visible" : "Hidden"}
                  </Button>
                  <Button id="showcase-presence-toggle-btn" variant="outline" onClick={() => setPresenceShown((s) => !s)}>
                    Presence: {presenceShown() ? "In" : "Out"}
                  </Button>
                  <Button id="showcase-shared-toggle-btn" variant="outline" onClick={moveHero}>
                    Shared Hero: {sharedExpanded() ? "Detail" : "Thumb"}
                  </Button>
                </row>

                <MotionGroup id="showcase-motion-group" mode="parallel" direction="row" gap={10}>
                  <Animated
                    id="showcase-animated-box"
                    prop="width"
                    from={120}
                    value={animatedWide() ? 240 : 120}
                    spring={motion.spring.snappy}
                    height={28}
                    radius={6}
                    background="#829D89"
                    padding={4}
                  >
                    <label color="#1B1C1A" fontWeight="bold">Animated Box</label>
                  </Animated>
                  <panel id="m0-spring-box" width={96} height={28} radius={6} background="#D6A477" padding={4}>
                    <label color="#1B1C1A" fontWeight="semibold">Spring</label>
                  </panel>
                  <SharedElement id="hero-thumb" sharedId="showcase-hero" autoTransition={false} width={110} height={32} radius={6} background={themes.dark.secondary} padding={6}>
                    <label fontSize={11}>Hero Thumb</label>
                  </SharedElement>
                  <SharedElement id="hero-detail" sharedId="showcase-hero" autoTransition={false} width={220} height={48} radius={10} background={themes.dark.primary} padding={8}>
                    <label color="#1B1C1A" fontSize={12} fontWeight="bold">Hero Detail (FLIP)</label>
                  </SharedElement>
                </MotionGroup>

                <row gap={8} align="center">
                  <Button id="showcase-tween-start-btn" size="sm" onClick={() => runTweenAction("start")}>Start Tween</Button>
                  <Button id="showcase-tween-pause-btn" size="sm" variant="secondary" onClick={() => runTweenAction("pause")}>Pause</Button>
                  <Button id="showcase-tween-resume-btn" size="sm" variant="secondary" onClick={() => runTweenAction("resume")}>Resume</Button>
                  <Button id="showcase-tween-finish-btn" size="sm" variant="outline" onClick={() => runTweenAction("finish")}>Finish</Button>
                  <Button id="showcase-tween-cancel-btn" size="sm" variant="destructive" onClick={() => runTweenAction("cancel")}>Cancel</Button>
                  <label id="showcase-tween-state-label" fontSize={11}>Tween: {tweenState()}</label>
                </row>
                <panel id="showcase-tween-box" width={110} height={24} radius={4} background={themes.dark.accent} padding={4}>
                  <label color="#1B1C1A" fontSize={11}>Tween Bar</label>
                </panel>

                <row gap={10}>
                  <Transition id="showcase-transition-card" show={transitionShown()} enterDuration={200} padding={8}>
                    <panel background={themes.dark.card} borderColor={themes.dark.primary} borderWidth={1} radius={6} padding={8}>
                      <label>Transition Target Card</label>
                    </panel>
                  </Transition>
                  <AnimatedPresence id="showcase-presence-card" present={presenceShown()} enterDuration={200} padding={8}>
                    <panel background={themes.dark.card} borderColor={themes.dark.accent} borderWidth={1} radius={6} padding={8}>
                      <label>AnimatedPresence Target</label>
                    </panel>
                  </AnimatedPresence>
                </row>

                <custom_paint
                  id="p0-vector-canvas"
                  width={360}
                  height={90}
                  paintCommands={[
                    { kind: "rect", x: 6, y: 6, w: 348, h: 78, color: { r: 0.106, g: 0.110, b: 0.102, a: 1.0 }, radius: 6 },
                    { kind: "line", x1: 18, y1: 68, x2: 340, y2: 68, width: 2, color: { r: 0.267, g: 0.278, b: 0.255, a: 1.0 } },
                    { kind: "path", fill: false, stroke_width: 2.5, color: { r: 0.510, g: 0.616, b: 0.537, a: 1.0 }, ops: [{ op: "move_to", x: 18, y: 60 }, { op: "curve_to", x: 140, y: 14, cx: 80, cy: 14 }, { op: "curve_to", x: 260, y: 52, cx: 200, cy: 52 }, { op: "line_to", x: 336, y: 22 }] },
                    { kind: "text", text: "Quadratic path", x: 66, y: 44, size: 12, color: { r: 0.957, g: 0.945, b: 0.918, a: 1.0 } },
                  ]}
                />
              </panel>
            </column>
          </Show>

          <Show when={section() === "compositor"}>
            <column id="showcase-compositor-panel" gap={6}>
              <Card id="compositor-g4-g5-card" title="Blur and opacity">
                <row gap={16}>
                  <column gap={4}>
                    <label fontSize={12}>Original</label>
                    <panel id="compositor-crisp-sibling" position="relative" width={112} height={48}>
                      <panel position="absolute" left={0} top={0} width={56} height={48} background="#101010" />
                      <panel position="absolute" left={56} top={0} width={56} height={48} background="#F0F0F0" />
                    </panel>
                  </column>
                  <column gap={4}>
                    <label id="compositor-blur-state" fontSize={12}>
                      {`${blurLabel()} · ${colorsSwapped() ? "Light first" : "Dark first"}`}
                    </label>
                    <panel
                      id="compositor-content-blur-auto"
                      position="relative"
                      width={112}
                      height={48}
                      contentBlur={blurRadius()}
                      onClick={() => setBlurRadius((radius) => radius === 65 ? 6 : 65)}
                    >
                      <panel position="absolute" left={0} top={0} width={56} height={48} background={colorsSwapped() ? "#F0F0F0" : "#101010"} />
                      <panel position="absolute" left={56} top={0} width={56} height={48} background={colorsSwapped() ? "#101010" : "#F0F0F0"} />
                    </panel>
                  </column>
                </row>
                <row gap={16}>
                  <column gap={4}>
                    <label fontSize={12}>Backdrop blur</label>
                    <panel id="compositor-backdrop-stage" position="relative" width={112} height={48}>
                      <panel position="absolute" left={0} top={0} width={56} height={48} background="#101010" />
                      <panel position="absolute" left={56} top={0} width={56} height={48} background="#F0F0F0" />
                      <panel id="compositor-backdrop-sheet" position="absolute" left={6} top={6} width={100} height={36}
                        radius={6} backdropBlur={6} borderColor="#829D89" borderWidth={1} />
                    </panel>
                  </column>
                  <column gap={4}>
                    <label fontSize={12}>Group opacity 50%</label>
                    <panel id="compositor-opacity-group" width={112} height={48} position="relative" groupOpacity={0.5}>
                      <panel position="absolute" left={0} top={0} width={72} height={48} background="#FF0000" />
                      <panel position="absolute" left={40} top={0} width={72} height={48} background="#0000FF" />
                    </panel>
                  </column>
                </row>
                <row gap={10} align="center">
                  <Button id="compositor-toggle-blur" size="sm" onClick={() => setBlurRadius((radius) => radius ? 0 : 6)}>
                    {blurRadius() ? "Disable blur" : "Enable blur"}
                  </Button>
                  <Button id="compositor-swap-colors" variant="outline" size="sm" onClick={() => setColorsSwapped((on) => !on)}>
                    Swap colors
                  </Button>
                  <label fontSize={12}>Click the blur sample to request 65 px or restore 6 px.</label>
                </row>
              </Card>
              <Card
                id="compositor-g3-card"
                title="Rotated controls"
                description="Click the rotated button or its surrounding area."
              >
                <row gap={12} align="center">
                  <panel
                    id="compositor-transform-stage"
                    position="relative"
                    width={240}
                    height={136}
                    radius={6}
                    background="#1B1C1A"
                    onClick={() => setStageMissClicks((n) => n + 1)}
                  >
                    <button
                      id="compositor-rotated-btn"
                      position="absolute"
                      left={20}
                      top={10}
                      width={76}
                      height={30}
                      radius={6}
                      padding={6}
                      background={themes.dark.primary}
                      color={themes.dark.primaryForeground}
                      transformOrigin={[0.0, 0.0]}
                      transform2d={{ translateX: 130, translateY: 20, rotateDeg: 90, scaleX: 1.25, scaleY: 1.25 }}
                      onClick={(ev: { stopPropagation?: () => void }) => {
                        ev?.stopPropagation?.();
                        setRotatedClicks((n) => n + 1);
                      }}
                    >
                      <label fontSize={12} fontWeight="bold" color={themes.dark.primaryForeground}>Rotated</label>
                    </button>
                  </panel>
                  <column gap={6}>
                    <label id="compositor-rotated-label">Rotated clicks: {rotatedClicks()}</label>
                    <label id="compositor-stage-miss-label">Stage misses: {stageMissClicks()}</label>
                  </column>
                </row>
              </Card>

              <Card id="compositor-g2-card" title="Blend modes">
                <panel id="compositor-blend-stage" width={220} height={62} position="relative" radius={6}>
                  <panel position="absolute" left={0} top={0} width={110} height={62} background="#80FF00" />
                  <panel position="absolute" left={110} top={0} width={110} height={62} background="#800080" />
                  <panel id="compositor-blend-multiply" position="absolute" left={14} top={8} width={82} height={46} blendMode="multiply" background="#808080" padding={4}>
                    <label fontSize={11} color="#FFFFFF">Multiply</label>
                  </panel>
                  <panel id="compositor-blend-screen" position="absolute" left={124} top={8} width={82} height={46} blendMode="screen" background="#808000" padding={4}>
                    <label fontSize={11} color="#FFFFFF">Screen</label>
                  </panel>
                </panel>
              </Card>
            </column>
          </Show>
        </column>
      </scroll>

      <StatusBar
        id="showcase-statusbar"
        leftText={`Section: ${section()} | Overlay: ${lastOverlayEvent()}`}
        items={[{ label: "Page", value: String(page()) }, { label: "Slider", value: `${sliderVal()}%` }]}
        rightText={`Tool: ${activeTool()}`}
      />
    </column>
  );
}

export default UIKitShowcaseApp;

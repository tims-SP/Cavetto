/**
 * Shared Pure-JSI Benchmark Driver for the 4 Standalone Release Benchmark Apps.
 *
 * Expects each framework entry (`benchmarks/apps/{solid,svelte,vue,react}`) to
 * register `globalThis.__cavettoBenchImpl` with:
 *   - create1k(startId)
 *   - replace1k(startId)
 *   - update10th(stepTag)
 *   - selectRow(rowId)
 *   - swapRows()
 *   - append1k(startId)
 *   - clearRows()
 *   - toggleTheme(nextTheme)
 *   - burstTick(seq)
 *   - flushSync()
 */
import { flush } from "../../shared/scene.js";

const ADJECTIVES = [
  "pretty", "large", "big", "small", "tall", "short", "long", "handsome",
  "plain", "quaint", "clean", "elegant", "easy", "angry", "crazy", "helpful",
  "mushy", "odd", "unsightly", "adorable", "important", "inexpensive", "cheap", "expensive", "fancy",
];
const COLOURS = [
  "red", "yellow", "blue", "green", "pink", "brown", "purple", "brown", "white", "black", "orange",
];
const NOUNS = [
  "table", "chair", "house", "bbq", "desk", "car", "pony", "cookie", "sandwich", "burger", "pizza", "mouse", "keyboard",
];

let nextRowId = 1;
let currentTheme = "dark";

export function buildRows(count = 1000) {
  const out = new Array(count);
  for (let i = 0; i < count; i++) {
    const id = nextRowId++;
    const label =
      ADJECTIVES[(id * 7) % ADJECTIVES.length] +
      " " +
      COLOURS[(id * 13) % COLOURS.length] +
      " " +
      NOUNS[(id * 17) % NOUNS.length];
    out[i] = { id, label };
  }
  return out;
}

export function resetRowIdCounter() {
  nextRowId = 1;
}

export function installBenchDriver(impl) {
  globalThis.__cavettoBenchStep = function (caseName, seq = 0) {
    switch (caseName) {
      case "create_1k":
        impl.create1k(buildRows(1000));
        break;
      case "replace_1k":
        impl.replace1k(buildRows(1000));
        break;
      case "partial_update_10th":
        impl.update10th(seq);
        break;
      case "select_row":
        impl.selectRow(seq);
        break;
      case "swap_rows":
        impl.swapRows();
        break;
      case "append_1k":
        impl.append1k(buildRows(1000));
        break;
      case "clear_rows":
        impl.clearRows();
        break;
      case "uikit_theme_toggle":
        currentTheme = currentTheme === "dark" ? "light" : "dark";
        impl.toggleTheme(currentTheme);
        break;
      case "burst_step":
        impl.burstTick(seq);
        break;
      default:
        throw new Error(`Unknown benchmark case: ${caseName}`);
    }
    impl.flushSync();
    return flush().length;
  };
}

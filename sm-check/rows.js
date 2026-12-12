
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

function buildRows(count = 1000) {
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
function work(){
  nextRowId=1;
  let sum=0;
  for(let j=0;j<10;j++){
    const rows=buildRows();
    for(const r of rows) sum=(sum+r.id+r.label.length)|0;
  }
  return sum;
}

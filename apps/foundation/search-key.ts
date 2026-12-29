// A query or fragment boundary can change Σ to final ς during lowercasing.
// Unicode CaseFolding.txt maps both forms to σ for caseless comparison.
export function foldSigma(text: string): string {
  return text.replace(/\u03C2/gu, "\u03C3");
}

// CJK keyboards can emit fullwidth letters, digits and spaces. Fold them
// before canonical composition, preserving punctuation and UTF-16 offsets.
export function foldSearchWidth(text: string): string {
  return text.replace(/[０-９Ａ-Ｚａ-ｚ\u3000]/gu, letter =>
    letter === "\u3000" ? " " : String.fromCharCode(letter.charCodeAt(0) - 0xfee0));
}

/** Compare canonically equivalent text without changing provider keys or display names. */
export function searchKey(text: string): string {
  return foldSigma(foldSearchWidth(text).normalize("NFC").toLowerCase());
}

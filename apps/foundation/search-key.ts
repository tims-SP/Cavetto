// A query or fragment boundary can change Σ to final ς during lowercasing.
// Unicode CaseFolding.txt maps both forms to σ for caseless comparison.
export function foldSigma(text: string): string {
  return text.replace(/\u03C2/gu, "\u03C3");
}

/** Compare canonically equivalent text without changing provider keys or display names. */
export function searchKey(text: string): string {
  return foldSigma(text.normalize("NFC").toLowerCase());
}

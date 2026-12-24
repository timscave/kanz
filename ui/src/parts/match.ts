/** A text as it is compared: small letters, without accents. */
export const plain = (text: string): string =>
  text
    .normalize("NFD")
    .replace(/\p{Diacritic}/gu, "")
    .toLowerCase();

/**
 * The indexes of the names that hold what was typed, the best first: a name that starts with it, then
 * one with a word that starts with it, then the others. `names` are already `plain`.
 */
export function matching(names: readonly string[], typed: string): number[] {
  const wanted = plain(typed.trim());
  if (wanted === "") return names.map((_, index) => index);
  const found: [number[], number[], number[]] = [[], [], []];
  names.forEach((name, index) => {
    const at = name.indexOf(wanted);
    if (at < 0) return;
    if (at === 0) found[0].push(index);
    else if (` ${name}`.includes(` ${wanted}`)) found[1].push(index);
    else found[2].push(index);
  });
  return found.flat();
}

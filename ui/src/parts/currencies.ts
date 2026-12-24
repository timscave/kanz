/** "Moroccan dirham", as it is written after a figure. */
function nameOf(code: string): string {
  const format = new Intl.NumberFormat("en", {
    style: "currency",
    currency: code,
    currencyDisplay: "name",
    maximumFractionDigits: 0,
  });
  return format.formatToParts(1).find((part) => part.type === "currency")?.value ?? code;
}

/** "MAD, Moroccan dirham" */
export const currencyWords = (code: string): string => `${code}, ${nameOf(code)}`;

/** Every currency the browser knows, as the options of a `Select`. */
export const currencies = (): { readonly id: string; readonly name: string }[] =>
  Intl.supportedValuesOf("currency").map((code) => ({ id: code, name: currencyWords(code) }));

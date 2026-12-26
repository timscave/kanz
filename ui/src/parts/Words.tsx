import "./Words.css";

/**
 * A sentence of the server. A command of Kanz in it is between backquotes, and is drawn as one. Any
 * other backquote is a person's own, in the name of a category or a title, and stays.
 */
export function Words({ text }: { readonly text: string }) {
  return text.split(/`(kanz [^`]+)`/).map((part, at) =>
    at % 2 === 1 ? (
      // biome-ignore lint/suspicious/noArrayIndexKey: the parts of one sentence never move
      <code key={at} className="command">
        {part}
      </code>
    ) : (
      part
    ),
  );
}

import "./Words.css";

/** A sentence of the server. A command in it is between backquotes, and is drawn as one. */
export function Words({ text }: { readonly text: string }) {
  return text.split("`").map((part, at) =>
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

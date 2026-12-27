import type { ReactNode } from "react";

interface Block {
  readonly kind: "title" | "item" | "text";
  readonly text: string;
}

/** The headings, items and paragraphs of the notes, each with its lines put together. */
export function blocksOf(notes: string): readonly Block[] {
  const blocks: Block[] = [];
  let isOpen = false;
  for (const line of notes.split("\n")) {
    const text = line.trim();
    const title = /^#{1,6}\s+(.*)$/.exec(text)?.[1];
    const item = /^[-*]\s+(.*)$/.exec(text)?.[1];
    const last = blocks.at(-1);
    if (text === "") isOpen = false;
    else if (title !== undefined) {
      blocks.push({ kind: "title", text: title });
      isOpen = false;
    } else if (item !== undefined) {
      blocks.push({ kind: "item", text: item });
      isOpen = true;
    } else if (isOpen && last) {
      blocks[blocks.length - 1] = { ...last, text: `${last.text} ${text}` };
    } else {
      blocks.push({ kind: "text", text });
      isOpen = true;
    }
  }
  return blocks;
}

/** `**bold**` and `` `code` `` are drawn, and a link is its words. Anything else is text as it is. */
function inline(text: string): ReactNode {
  const words = text.replace(/\[([^\]]+)\]\([^)\s]+\)/g, "$1");
  return words.split(/(\*\*[^*]+\*\*|`[^`]+`)/).map((part, at) => {
    const key = at;
    if (/^\*\*[^*]+\*\*$/.test(part)) return <b key={key}>{part.slice(2, -2)}</b>;
    if (/^`[^`]+`$/.test(part)) return <code key={key}>{part.slice(1, -1)}</code>;
    return part;
  });
}

/** What is new in a release, from its Markdown. */
export function ReleaseNotes({ notes }: { readonly notes: string }) {
  const drawn: ReactNode[] = [];
  let items: ReactNode[] = [];
  const blocks = blocksOf(notes);
  if (blocks.length === 0) return <p className="update-none">This release has no notes.</p>;
  blocks.forEach(({ kind, text }, at) => {
    const key = `${at}`;
    if (kind === "item") {
      items.push(<li key={key}>{inline(text)}</li>);
      if (blocks[at + 1]?.kind === "item") return;
      drawn.push(<ul key={key}>{items}</ul>);
      items = [];
    } else if (kind === "title") drawn.push(<h3 key={key}>{inline(text)}</h3>);
    else drawn.push(<p key={key}>{inline(text)}</p>);
  });
  return drawn;
}

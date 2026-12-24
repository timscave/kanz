import { useLayoutEffect, useRef, useState } from "react";
import { classes } from "./classes";
import { type Place, placeLabels } from "./labels";
import { type Amount, hue } from "./types";
import "./Strip.css";

export interface StripPart {
  readonly name: string;
  /** The group's colour. The part of the smaller groups has none and is grey. */
  readonly colour?: string;
  readonly had: Amount;
  /** What was spent, above zero. */
  readonly spent: Amount;
}

interface StripProps {
  /** In the order they are drawn, the smaller groups together as the last one. */
  readonly parts: readonly StripPart[];
  readonly readyToAssign: Amount;
}

/** The month as one bar: what each group has, what of it was spent, and what has no job yet. */
export function Strip({ parts, readyToAssign }: StripProps) {
  const strip = useRef<HTMLDivElement>(null);
  const names = useRef<HTMLDivElement>(null);
  const [places, setPlaces] = useState<readonly (Place | undefined)[]>([]);
  const ready = Math.max(0, readyToAssign.milli);
  const whole = parts.reduce((sum, part) => sum + part.had.milli, ready);
  const share = (milli: number) => `${whole > 0 ? (milli / whole) * 100 : 0}%`;

  // The labels are placed by their widths in the font, so again when the window or the font changes.
  useLayoutEffect(() => {
    const place = () => {
      if (!strip.current || !names.current) return;
      const start = strip.current.getBoundingClientRect();
      const bars = [...strip.current.children].map((bar) => bar.getBoundingClientRect());
      const next = [...names.current.children].map((name, index) => {
        const words = [...name.children].map((child) => child.getBoundingClientRect());
        const bar = bars[index] ?? start;
        const from = words[0]?.left ?? 0;
        return {
          left: bar.left - start.left,
          right: bar.right - start.left,
          full: (words.at(-1)?.right ?? 0) - from,
          short: words[0]?.width ?? 0,
          weight: parts[index]?.had.milli ?? 0,
          last: index === parts.length,
        };
      });
      setPlaces(placeLabels(next, start.width));
    };
    place();
    let current = true;
    void document.fonts?.ready.then(() => current && place());
    const watch = typeof ResizeObserver === "undefined" ? undefined : new ResizeObserver(place);
    if (strip.current) watch?.observe(strip.current);
    return () => {
      current = false;
      watch?.disconnect();
    };
  }, [parts]);

  const label = (index: number) => {
    const place = places[index];
    return {
      className: classes(place?.short && "short", !place && "hidden"),
      style: { left: place?.left ?? 0 },
    };
  };

  return (
    <div className="strip">
      <div ref={strip} className="strip-bars" aria-hidden="true">
        {parts.map(({ name, colour, had, spent }) => (
          <div key={name} style={{ ...hue(colour ?? "var(--rest)"), width: share(had.milli) }}>
            <i style={{ width: `${Math.min(100, (spent.milli / had.milli) * 100)}%` }} />
          </div>
        ))}
        {ready > 0 && <div className="ready" style={{ width: share(ready) }} />}
      </div>
      <div ref={names} className="strip-names">
        {parts.map(({ name, had }, index) => (
          <div key={name} {...label(index)}>
            <b>{name}</b>
            <span>{had.text}</span>
          </div>
        ))}
        {ready > 0 && (
          <div {...label(parts.length)}>
            <b className="ready">Ready to assign</b>
          </div>
        )}
      </div>
    </div>
  );
}

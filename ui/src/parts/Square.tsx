import { hue } from "./types";
import "./Square.css";

/** The square in the colour of a group. */
export function Square({ colour, size = 9 }: { readonly colour: string; readonly size?: number }) {
  return <i className="square" style={{ ...hue(colour), width: size, height: size }} />;
}

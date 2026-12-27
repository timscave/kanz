import type { LaterChange, Problem } from "../api/generated";
import type { Loaded } from "./server";

/** Where the page stands: what the module says after everything that may move it. */
export interface Status {
  /** The version the server confirmed. */
  readonly version: number;
  /** The opening of a budget file that it is of. */
  readonly opened: string;
  /** The first part of it. With another one, a number may stand for another record. */
  readonly history: string;
  /** The version to follow the event stream from. */
  readonly follow: number;
  /** Another number each time what is shown may have changed. */
  readonly turn: number;
  readonly today: string;
  readonly undo: LaterChange | null;
  readonly redo: LaterChange | null;
  /** Whether those two are of this version. */
  readonly next_is_known: boolean;
  /** The budget has to be loaded again. */
  readonly lost: boolean;
}

/** `unknown` when it takes something the page does not have, and the server does. */
export type RulesAnswer<T> =
  | { readonly ok: T; readonly problem?: undefined }
  | { readonly problem: Problem; readonly ok?: undefined }
  | "unknown";

interface Exports extends WebAssembly.Exports {
  readonly memory: WebAssembly.Memory;
  readonly kanz_input: (length: number) => number;
  readonly kanz_call: () => number;
  readonly kanz_length: () => number;
}

/** `application/wasm` compiles while it loads. An address without that type loads first. */
export async function compile(address: string): Promise<WebAssembly.Module> {
  const response = await fetch(address);
  if (!response.ok) throw new Error(`The rules cannot be loaded: ${response.status}`);
  return response.headers.get("content-type") === "application/wasm"
    ? WebAssembly.compileStreaming(response)
    : WebAssembly.compile(await response.arrayBuffer());
}

/** `kanz-core` and `kanz-ops`, asked in JSON. See `crates/kanz-wasm`. */
export class Rules {
  readonly #module: Exports;
  readonly #encoder = new TextEncoder();
  readonly #decoder = new TextDecoder();

  private constructor(instance: WebAssembly.Instance) {
    this.#module = instance.exports as Exports;
  }

  static async start(module: WebAssembly.Module): Promise<Rules> {
    return new Rules(await WebAssembly.instantiate(module, {}));
  }

  /** The answer as it is written, which tells an unchanged one without reading it. */
  text(question: string | readonly Uint8Array[]): string {
    const parts = typeof question === "string" ? [this.#encoder.encode(question)] : question;
    const { memory, kanz_input, kanz_call, kanz_length } = this.#module;
    let at = kanz_input(parts.reduce((length, part) => length + part.length, 0));
    for (const part of parts) {
      new Uint8Array(memory.buffer, at, part.length).set(part);
      at += part.length;
    }
    const answer = kanz_call();
    return this.#decoder.decode(new Uint8Array(memory.buffer, answer, kanz_length()));
  }

  ask<T>(question: string | object): RulesAnswer<T> {
    return JSON.parse(
      this.text(typeof question === "string" ? question : JSON.stringify(question)),
    );
  }

  /** For a question that has an answer whatever a person did. */
  must<T>(question: string | object): T {
    return certain(this.ask<T>(question));
  }

  /** Loads a snapshot as it came, without reading it here. */
  load({ opened, start }: Loaded): Status {
    const before = `{"load":{"opened":${JSON.stringify(opened)},"start":`;
    const parts = [this.#encoder.encode(before), start, this.#encoder.encode("}}")];
    return certain(JSON.parse(this.text(parts)));
  }
}

function certain<T>(answer: RulesAnswer<T>): T {
  if (answer === "unknown") throw new Error("The rules do not know this.");
  if (answer.problem) throw new Error(answer.problem.message);
  return answer.ok;
}

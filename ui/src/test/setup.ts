import { cleanup, configure } from "@testing-library/react";
import { afterEach } from "vitest";

// How long `waitFor` and `findBy…` wait: by default 1 s, which a busy machine passes.
configure({ asyncUtilTimeout: 20_000 });

// The checks under scripts/ run in Node, without a page.
if (typeof document !== "undefined") {
  afterEach(cleanup);

  // jsdom stamps an event with the date. In a browser it is a time of `performance.now()`.
  const { get: dateOf } = Object.getOwnPropertyDescriptor(Event.prototype, "timeStamp") ?? {};
  Object.defineProperty(Event.prototype, "timeStamp", {
    configurable: true,
    enumerable: true,
    get(this: Event) {
      return performance.now() - (Date.now() - dateOf?.call(this));
    },
  });

  // jsdom has no modal dialog: enough of one for what the page asks of it.
  HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) {
    this.open = true;
    this.querySelector<HTMLElement>("input, button")?.focus();
  };
  HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) {
    this.open = false;
  };
}

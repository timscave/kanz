import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { createMemoryRouter } from "react-router";
import { expect, onTestFinished, test, vi } from "vitest";
import { App } from "./App";
import type { MockServer } from "./mock/MockServer";
import { routes } from "./routes";
import { Rules } from "./store/rules";
import { Store } from "./store/Store";
import type { Follower, Server } from "./store/server";
import { mockModule, openSample } from "./test/page";

/** The app on the sample, with a server that can go on with another budget, or be started again. */
async function openSwapping(at: string) {
  const [one, two] = [(await openSample()).server, (await openSample("started")).server];
  let served: { readonly of: MockServer; readonly opened: string } = { of: one, opened: "a-1" };
  let follower: Follower | undefined;
  const call = vi.fn<Server["call"]>(async (name, input) => {
    const { of, opened } = served;
    return { ...(await of.call(name, input)), opened };
  });
  const server: Server = {
    snapshot: async () => ({ ...(await served.of.snapshot()), opened: served.opened }),
    follow: (_, __, one) => {
      follower = one;
      queueMicrotask(() => one.connected(true));
      return () => {};
    },
    call,
  };
  const store = new Store(await Rules.start(await mockModule()), server, await server.snapshot());
  onTestFinished(() => store.close());
  const router = createMemoryRouter(routes, { initialEntries: [at] });
  render(<App router={router} store={store} />);
  const serve = (next: typeof served) =>
    act(async () => {
      served = next;
      follower?.restart();
    });
  return {
    store,
    router,
    call,
    startAgain: () => serve({ of: one, opened: "a-2" }),
    replace: () => serve({ of: two, opened: "b-3" }),
  };
}

const place = ({ state }: Awaited<ReturnType<typeof openSwapping>>["router"]) =>
  state.location.pathname + state.location.search;
const title = () => screen.queryByRole<HTMLInputElement>("combobox", { name: "Title" });
const add = async () => {
  fireEvent.click(await screen.findByRole("button", { name: /add transaction/i }));
  return waitFor(() => {
    const field = title();
    if (!field) throw new Error("There is no form.");
    return field;
  });
};

test("a form stays when the server was started again, and closes for another budget (R49, R52)", async () => {
  const { router, startAgain, replace } = await openSwapping("/budget");
  fireEvent.change(await add(), { target: { value: "Market" } });
  await startAgain();
  expect(title()?.value).toBe("Market");

  await replace();
  expect(title()).toBeNull();
  expect(place(router)).toBe("/budget");
  // What was typed was about the budget before.
  expect((await add()).value).toBe("");
});

test("an address that names a record is left with its budget (R52)", async () => {
  const { router, replace } = await openSwapping("/goals?open=74&change=yes");
  await screen.findAllByRole("region", { name: /./ });
  await replace();
  expect(place(router)).toBe("/goals");

  const account = await openSwapping("/accounts/1");
  await account.replace();
  expect(place(account.router)).toBe("/");
});

test("an undo from a list says what the list had seen (R49)", async () => {
  const { store, call } = await openSwapping("/history?open=667");
  const seen = store.status().version;
  const band = within(await screen.findByRole("region", { name: /^Moved 300\.00/ }));
  fireEvent.click(await band.findByRole("button", { name: "Undo this change" }));
  await waitFor(() => expect(store.waiting()).toBe(0));
  expect(call).toHaveBeenCalledWith(
    "undo",
    expect.objectContaining({ change: 667, based_on: seen }),
    "a-1",
  );
});

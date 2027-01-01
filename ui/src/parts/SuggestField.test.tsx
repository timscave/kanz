import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { expect, test } from "vitest";
import { SuggestField } from "./SuggestField";

const OPTIONS = ["Café du coin", "Market", "Cafétéria"].map((name) => ({ id: name, name }));

function Field() {
  const [value, setValue] = useState("");
  return (
    <>
      <SuggestField label="Title" options={OPTIONS} value={value} onChange={setValue} />
      <button type="button">After</button>
    </>
  );
}
const field = () => screen.getByRole<HTMLInputElement>("combobox", { name: "Title" });
const names = () => screen.queryAllByRole("option").map((option) => option.textContent);

async function start() {
  const user = userEvent.setup();
  render(<Field />);
  await user.click(field());
  return user;
}

test("what is typed stays, whatever is offered", async () => {
  const user = await start();
  expect(names()).toEqual(["Café du coin", "Market", "Cafétéria"]);
  await user.keyboard("Caf");
  expect(names()).toEqual(["Café du coin", "Cafétéria"]);
  await user.keyboard("{Enter}");
  expect(field().value).toBe("Caf");
  await user.tab();
  expect(field().value).toBe("Caf");
  expect(names()).toEqual([]);
});

test("the arrows go through what is offered, and Enter or Tab takes it", async () => {
  const user = await start();
  await user.keyboard("caf{ArrowDown}{ArrowDown}{Enter}");
  expect(field().value).toBe("Cafétéria");
  await user.clear(field());
  await user.keyboard("caf{ArrowDown}");
  await user.tab();
  expect(field().value).toBe("Café du coin");
  expect(document.activeElement).toBe(screen.getByRole("button", { name: "After" }));
});

test("a click takes a line, and Esc closes the list", async () => {
  const user = await start();
  await user.click(screen.getByRole("option", { name: "Market" }));
  expect(field().value).toBe("Market");
  expect(document.activeElement).toBe(field());
  await user.keyboard("{Backspace}");
  expect(names()).toEqual(["Market"]);
  await user.keyboard("{Escape}");
  expect(names()).toEqual([]);
  expect(field().value).toBe("Marke");
});

test("why it was refused is read with it, and one that is switched off offers nothing", async () => {
  const user = userEvent.setup();
  const props = { label: "Title", options: OPTIONS, value: "", onChange: () => {} };
  const { rerender } = render(<SuggestField {...props} error="Give it a title." />);
  expect(field().getAttribute("aria-invalid")).toBe("true");
  const why = document.getElementById(field().getAttribute("aria-describedby") ?? "");
  expect(why?.textContent).toBe("Give it a title.");
  rerender(<SuggestField {...props} disabled />);
  await user.click(field());
  expect(names()).toEqual([]);
});

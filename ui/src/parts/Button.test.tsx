import { render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router";
import { expect, test } from "vitest";
import { Button, LinkButton } from "./Button";

const button = (name: string) => screen.getByRole("button", { name });

test("a button is grey, unless it says how much it weighs", () => {
  render(
    <>
      <Button>Cancel</Button>
      <Button look="main">Save</Button>
      <Button look="minor" icon="home">
        Pin to Home
      </Button>
      <Button look="danger" icon="trash">
        Delete
      </Button>
    </>,
  );
  expect(button("Cancel").className).toBe("button plain");
  expect(button("Save").className).toBe("button main");
  expect(button("Pin to Home").className).toBe("button minor");
  expect(button("Delete").className).toBe("button danger");
  expect(button("Delete").querySelector("svg")).toBeTruthy();
});

test("a figure is a word of its own in the name", () => {
  render(<Button figure="200.00">Fund this month</Button>);
  expect(button("Fund this month 200.00").querySelector(".button-figure")?.textContent).toBe(
    "200.00",
  );
});

test("why a button cannot be used is beside it, and read out with it", () => {
  const { rerender } = render(
    <Button disabled why="Nothing to fund">
      Fund targets
    </Button>,
  );
  const why = screen.getByText("Nothing to fund");
  expect(button("Fund targets").nextElementSibling).toBe(why);
  expect(button("Fund targets").getAttribute("aria-describedby")).toBe(why.id);
  rerender(<Button why="Nothing to fund">Fund targets</Button>);
  expect(screen.queryByText("Nothing to fund")).toBeNull();
  expect(button("Fund targets").hasAttribute("aria-describedby")).toBe(false);
});

test("a button that leads to another screen is a link", () => {
  render(
    <MemoryRouter>
      <LinkButton icon="budget" to="/budget">
        Open in Budget
      </LinkButton>
    </MemoryRouter>,
  );
  const link = screen.getByRole("link", { name: "Open in Budget" });
  expect(link.getAttribute("href")).toBe("/budget");
  expect(link.className).toBe("button minor");
});

// @vitest-environment node

import { fileURLToPath } from "node:url";
import { build } from "vite";
import { expect, test, vi } from "vitest";

test("a build for use has no gallery and no sample, and asks nothing of the network", async () => {
  // Vitest sets it to `test`, and Vite takes anything but `production` for a build to work on.
  vi.stubEnv("NODE_ENV", "production");
  const { output } = await build({
    root: fileURLToPath(new URL("..", import.meta.url)),
    mode: "production",
    logLevel: "error",
    build: { write: false },
  });
  const names = output.map((file) => file.fileName).join("\n");
  expect(names).not.toMatch(/gallery|mock/i);
  expect(output.filter((file) => file.fileName.endsWith(".woff2"))).toHaveLength(4);
  // A file of its own compiles while it loads, and the policy of the page allows no `data:`.
  expect(output.filter((file) => file.fileName.endsWith(".wasm"))).toHaveLength(1);

  const modules = output.flatMap((file) => Object.keys(file.modules ?? {}));
  expect(modules.some((module) => module.endsWith("src/frame/Frame.tsx"))).toBe(true);
  expect(modules.filter((module) => /src\/(gallery|mock)\/|sample\.json/.test(module))).toEqual([]);

  const styles = output.filter((file) => /\.(css|html)$/.test(file.fileName));
  for (const { fileName, source } of styles) {
    expect(String(source), fileName).not.toMatch(/https?:\/\//);
  }
});

import react from "@vitejs/plugin-react";
import { configDefaults, defineConfig } from "vitest/config";
import { kanzServer } from "./scripts/serve.mjs";
import { wasm } from "./scripts/wasm.mjs";

// A test of a time budget measures the wall clock, so no other test file may run beside it.
const TIMING = "**/*.timing.test.{ts,tsx}";

export default defineConfig(({ mode }) => {
  wasm("use");
  if (mode !== "production") wasm("mock");
  return {
    plugins: [react(), kanzServer()],
    // Relative asset paths, so one build works at `/` and under `kanz://`. Routes are in the hash.
    base: "./",
    // The icons, the tokens and the sample budget are in `docs/design`.
    server: { fs: { allow: [".."] } },
    test: {
      environment: "jsdom",
      setupFiles: ["src/test/setup.ts"],
      // The groups run one after the other: first every other file in parallel, then the timing ones.
      projects: [
        {
          extends: true,
          test: {
            name: "tests",
            // These measure no time: the limit only stops one that hangs, and a busy machine is slow.
            testTimeout: 30_000,
            exclude: [...configDefaults.exclude, TIMING],
            sequence: { groupOrder: 0 },
          },
        },
        {
          extends: true,
          test: {
            name: "timing",
            include: [TIMING],
            testTimeout: 30_000,
            fileParallelism: false,
            sequence: { groupOrder: 1 },
          },
        },
      ],
    },
  };
});

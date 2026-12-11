/// <reference types="vitest/config" />
import { defineConfig } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";
import { svelteTesting } from "@testing-library/svelte/vite";

export default defineConfig({
  // `svelteTesting` only acts under vitest: browser build of Svelte + DOM cleanup per test.
  // Component tests opt into jsdom per file (`// @vitest-environment jsdom`); the rest stay
  // in the default node environment.
  plugins: [svelte(), svelteTesting()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
  },
  test: {
    include: ["src/**/*.test.ts"],
    css: { include: [/tokens\.css/] },
  },
});

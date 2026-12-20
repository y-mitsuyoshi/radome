import { describe, expect, it } from "vitest";

interface NodeFsSubset {
  existsSync(path: URL): boolean;
  readdirSync(path: URL): string[];
  readFileSync(path: URL, encoding: "utf8"): string;
}

const nonTestSources = import.meta.glob<string>(
  ["../**/*.ts", "../**/*.tsx", "!../**/*.test.ts", "!../**/*.test.tsx"],
  { query: "?raw", import: "default", eager: true },
);

describe("Security & Production Bundle Invariants", () => {
  it("keeps all non-test frontend sources free of forbidden browser storage, direct fetch, and unsafe HTML APIs", () => {
    const entries = Object.entries(nonTestSources);
    expect(entries.length).toBeGreaterThan(5);

    const forbidden: Array<[string, RegExp]> = [
      ["localStorage", /\blocalStorage\b/],
      ["indexedDB", /\bindexedDB\b/],
      ["direct fetch(", /(?<![A-Za-z0-9_])fetch\s*\(/],
      ["dangerouslySetInnerHTML", /\bdangerouslySetInnerHTML\b/],
      ["allow-scripts", /allow-scripts/],
      ["allow-same-origin", /allow-same-origin/],
    ];

    for (const [file, content] of entries) {
      for (const [label, pattern] of forbidden) {
        expect(pattern.test(content), `${file} must not contain ${label}`).toBe(false);
      }
    }
  });

  it("ensures production dist bundle has 0 mock IPC markers and retains Tauri invoke", async () => {
    const fsModuleName = "node:fs";
    const fs = (await import(/* @vite-ignore */ fsModuleName)) as NodeFsSubset;
    const distAssetsUrl = new URL("../../dist/assets/", import.meta.url);
    if (!fs.existsSync(distAssetsUrl)) {
      return;
    }

    const jsFiles = fs.readdirSync(distAssetsUrl).filter((name) => name.endsWith(".js"));
    expect(jsFiles.length).toBeGreaterThan(0);

    const combined = jsFiles
      .map((name) => fs.readFileSync(new URL(name, distAssetsUrl), "utf8"))
      .join("\n");

    for (const marker of ["radome-mock-fixture", "createMockIpc", "mock-exec-", "mock-large"]) {
      expect(combined.includes(marker), `prod bundle must not contain ${marker}`).toBe(false);
    }
    expect(combined.includes("invoke")).toBe(true);
  });
});

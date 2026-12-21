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
      ["sessionStorage", /\bsessionStorage\b/],
      ["indexedDB", /\bindexedDB\b/],
      ["document.cookie", /\bdocument\s*\.\s*cookie\b/],
      ["direct fetch(", /(?<![A-Za-z0-9_])fetch\s*\(/],
      ["dangerouslySetInnerHTML", /\bdangerouslySetInnerHTML\b/],
      ["innerHTML", /\binnerHTML\b/],
      ["outerHTML", /\bouterHTML\b/],
      ["eval(", /(?<![A-Za-z0-9_])eval\s*\(/],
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
    expect(
      fs.existsSync(distAssetsUrl),
      `dist/assets must exist and be built before this test runs (expected at ${distAssetsUrl.pathname}); run \`pnpm build\``,
    ).toBe(true);

    const jsFiles = fs.readdirSync(distAssetsUrl).filter((name) => name.endsWith(".js"));
    expect(jsFiles.length, "dist/assets must contain at least one built .js file").toBeGreaterThan(0);

    const combined = jsFiles
      .map((name) => fs.readFileSync(new URL(name, distAssetsUrl), "utf8"))
      .join("\n");

    for (const marker of ["radome-mock-fixture", "createMockIpc", "mock-exec-", "mock-large"]) {
      expect(combined.includes(marker), `prod bundle must not contain ${marker}`).toBe(false);
    }
    expect(combined.includes("invoke"), "prod bundle must retain Tauri invoke").toBe(true);
    expect(
      combined.includes("execute_http_request"),
      "prod bundle must retain the Tauri execute_http_request command",
    ).toBe(true);
  });
});

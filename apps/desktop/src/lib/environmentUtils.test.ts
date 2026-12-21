import { describe, expect, it } from "vitest";
import {
  flattenEnvironmentRows,
  mergeEnvironmentVariables,
  type EnvironmentRowView,
} from "./environmentUtils";
import type { EnvironmentDto } from "./types";

function env(name: string, variables: Record<string, string>): EnvironmentDto {
  return { name, fileName: `${name}.yaml`, variables };
}

const sampleEnvironments: EnvironmentDto[] = [
  env("prod", { BASE_URL: "https://prod.example", API_VERSION: "v9", PROD_ONLY: "1" }),
  env("dev", { BASE_URL: "http://dev.example" }),
  env("base", { BASE_URL: "https://base.example", API_VERSION: "v1", EMPTY: "" }),
];

describe("mergeEnvironmentVariables", () => {
  it("merges base + active layers with later layers winning", () => {
    expect(mergeEnvironmentVariables(sampleEnvironments, ["base", "dev"])).toEqual({
      BASE_URL: "http://dev.example",
      API_VERSION: "v1",
      EMPTY: "",
    });
  });

  it("ignores missing layers and supports custom layer names", () => {
    expect(
      mergeEnvironmentVariables(sampleEnvironments, ["base", "staging", "dev", "qa"]),
    ).toEqual({
      BASE_URL: "http://dev.example",
      API_VERSION: "v1",
      EMPTY: "",
    });
    expect(mergeEnvironmentVariables(sampleEnvironments, ["prod"])).toEqual({
      BASE_URL: "https://prod.example",
      API_VERSION: "v9",
      PROD_ONLY: "1",
    });
    expect(mergeEnvironmentVariables(sampleEnvironments, ["base", "prod"])).toEqual({
      BASE_URL: "https://prod.example",
      API_VERSION: "v9",
      EMPTY: "",
      PROD_ONLY: "1",
    });
  });

  it("follows layer order rather than the environments array order", () => {
    expect(mergeEnvironmentVariables(sampleEnvironments, ["prod", "base"])).toEqual({
      BASE_URL: "https://base.example",
      API_VERSION: "v1",
      EMPTY: "",
      PROD_ONLY: "1",
    });
  });

  it("returns an empty object for empty inputs and does not mutate sources", () => {
    expect(mergeEnvironmentVariables([], ["base", "dev"])).toEqual({});
    expect(mergeEnvironmentVariables(sampleEnvironments, [])).toEqual({});
    const merged = mergeEnvironmentVariables(sampleEnvironments, ["base", "dev"]);
    merged.BASE_URL = "mutated";
    expect(sampleEnvironments.find((e) => e.name === "dev")?.variables.BASE_URL).toBe(
      "http://dev.example",
    );
  });
});

describe("flattenEnvironmentRows", () => {
  it("flattens environment files into enabled, uniquely-identified rows", () => {
    const rows = flattenEnvironmentRows([
      env("base", { BASE_URL: "https://base.example", API_VERSION: "v1", EMPTY: "" }),
      env("dev", { BASE_URL: "http://dev.example" }),
      env("prod", { PROD_ONLY: "1" }),
    ]);

    expect(rows).toEqual([
      {
        id: "env-base-0",
        key: "BASE_URL",
        value: "https://base.example",
        layer: "base",
        enabled: true,
      },
      { id: "env-base-1", key: "API_VERSION", value: "v1", layer: "base", enabled: true },
      { id: "env-base-2", key: "EMPTY", value: "", layer: "base", enabled: true },
      {
        id: "env-dev-0",
        key: "BASE_URL",
        value: "http://dev.example",
        layer: "dev",
        enabled: true,
      },
      { id: "env-prod-0", key: "PROD_ONLY", value: "1", layer: "prod", enabled: true },
    ]);
    const ids = rows.map((row) => row.id);
    expect(new Set(ids).size).toBe(ids.length);
  });

  it("handles empty environment lists and layers without variables", () => {
    expect(flattenEnvironmentRows([])).toEqual([]);
    expect(flattenEnvironmentRows([env("qa", {}), env("base", { A: "1" })])).toEqual([
      { id: "env-base-0", key: "A", value: "1", layer: "base", enabled: true },
    ]);
  });

  it("produces stable ids across repeated calls and supports the UI row shape", () => {
    const first = flattenEnvironmentRows(sampleEnvironments);
    const second = flattenEnvironmentRows(sampleEnvironments);
    expect(first).toEqual(second);
    const row: EnvironmentRowView | undefined = first[0];
    expect(row).toBeDefined();
    expect(typeof row?.id).toBe("string");
    expect(typeof row?.layer).toBe("string");
  });
});

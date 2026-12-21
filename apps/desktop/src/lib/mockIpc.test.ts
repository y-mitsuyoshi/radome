import { describe, expect, it } from "vitest";
import { RADOME_MOCK_MARKER, createMockIpc } from "./mockIpc";
import { splitPayloadLines } from "./payloadRange";
import type { ExecuteHttpArgs } from "./tauri";

function args(url: string, overrides: Partial<ExecuteHttpArgs> = {}): ExecuteHttpArgs {
  return {
    method: "GET",
    url,
    headers: [["accept", "application/json"]],
    body: null,
    ...overrides,
  };
}

function utf8Length(text: string): number {
  return new TextEncoder().encode(text).length;
}

const expectedTiming = {
  ttfb_ms: 12.5,
  download_ms: 3.2,
  total_ms: 15.7,
  redirects_followed: 0,
};

describe("createMockIpc", () => {
  it("returns an inline 200 JSON summary for default URLs", async () => {
    const backend = createMockIpc();
    const summary = await backend.execute(args("http://mock.invalid/users"));
    expect(summary.status).toBe(200);
    expect(summary.finalUrl).toBe("http://mock.invalid/users");
    expect(summary.isSpilled).toBe(false);
    expect(summary.previewText).not.toBeNull();
    const preview = summary.previewText ?? "";
    expect(JSON.parse(preview)).toMatchObject({
      ok: true,
      status: 200,
      method: "GET",
      url: "http://mock.invalid/users",
      source: RADOME_MOCK_MARKER,
    });
    expect(summary.totalLines).toBe(splitPayloadLines(preview).length);
    expect(summary.totalBytes).toBe(utf8Length(preview));
    expect(summary.sha256Hex).toMatch(/^[0-9a-f]{64}$/);
    expect(summary.timing).toEqual(expectedTiming);
    expect(summary.headers).toContainEqual(["content-type", "application/json"]);
    expect(summary.headers).toContainEqual(["x-radome-mock", "radome-mock-fixture"]);
  });

  it("assigns unique execution ids and never echoes request header values", async () => {
    const backend = createMockIpc();
    const first = await backend.execute(
      args("http://mock.invalid/echo", {
        headers: [["x-client-secret", "s3cr3t-header-value"]],
      }),
    );
    const second = await backend.execute(args("http://mock.invalid/echo"));
    expect(first.executionId).not.toBe(second.executionId);
    const serialized = JSON.stringify(first);
    expect(serialized).not.toContain("s3cr3t-header-value");
    expect(serialized).not.toContain("x-client-secret");
  });

  it("returns an inline 404 summary for mock-404 URLs", async () => {
    const backend = createMockIpc();
    const summary = await backend.execute(args("http://mock.invalid/mock-404"));
    expect(summary.status).toBe(404);
    expect(summary.isSpilled).toBe(false);
    expect(summary.previewText).toContain('"status": 404');
    expect(summary.timing).toEqual(expectedTiming);
  });

  it("returns a deterministic spilled summary for mock-large URLs", async () => {
    const backend = createMockIpc();
    const first = await backend.execute(args("http://mock.invalid/mock-large"));
    const second = await backend.execute(args("http://mock.invalid/mock-large"));
    expect(first.status).toBe(200);
    expect(first.isSpilled).toBe(true);
    expect(first.previewText).toBeNull();
    expect(first.totalLines).toBe(5000);
    expect(first.headers).toContainEqual(["content-type", "application/x-ndjson"]);
    expect(first.headers).toContainEqual(["x-radome-mock", "radome-mock-fixture"]);
    expect(first.totalBytes).toBe(second.totalBytes);
    expect(first.sha256Hex).toBe(second.sha256Hex);
    expect(first.sha256Hex).toMatch(/^[0-9a-f]{64}$/);

    const chunks: string[] = [];
    for (let start = 0; start < 5000; start += 2000) {
      chunks.push(await backend.fetchLines(first.executionId, start, 2000));
    }
    const payload = chunks.join("");
    expect(payload.endsWith("\n")).toBe(true);
    expect(splitPayloadLines(payload)).toHaveLength(5000);
    expect(first.totalBytes).toBe(utf8Length(payload));
    const lines = splitPayloadLines(payload);
    expect(JSON.parse(lines[0] ?? "")).toEqual({ id: 0, label: "record-0", active: true });
    expect(JSON.parse(lines[4999] ?? "")).toEqual({
      id: 4999,
      label: "record-4999",
      active: false,
    });
  });

  it("fetches line slices with a trailing newline and clamps count to 2000", async () => {
    const backend = createMockIpc();
    const summary = await backend.execute(args("http://mock.invalid/mock-large"));
    const expectedSlice = [
      JSON.stringify({ id: 10, label: "record-10", active: true }),
      JSON.stringify({ id: 11, label: "record-11", active: false }),
      JSON.stringify({ id: 12, label: "record-12", active: true }),
    ].join("\n");
    await expect(backend.fetchLines(summary.executionId, 10, 3)).resolves.toBe(
      `${expectedSlice}\n`,
    );

    const clamped = await backend.fetchLines(summary.executionId, 0, 999999);
    expect(splitPayloadLines(clamped)).toHaveLength(2000);
    expect(clamped.endsWith("\n")).toBe(true);

    const tail = await backend.fetchLines(summary.executionId, 4998, 10);
    expect(splitPayloadLines(tail)).toHaveLength(2);
    await expect(backend.fetchLines(summary.executionId, 5000, 10)).resolves.toBe("");

    const negativeStart = await backend.fetchLines(summary.executionId, -5, 2);
    expect(splitPayloadLines(negativeStart)).toHaveLength(2);
    expect(JSON.parse(splitPayloadLines(negativeStart)[0] ?? "")).toMatchObject({ id: 0 });
    await expect(backend.fetchLines(summary.executionId, 0, 0)).resolves.toBe("");
  });

  it("rejects fetchLines for an unknown execution id", async () => {
    const backend = createMockIpc();
    await expect(backend.fetchLines("does-not-exist", 0, 10)).rejects.toThrow(
      "mock: unknown execution does-not-exist",
    );
  });

  it("rejects execute for mock-error URLs and mock://error", async () => {
    const backend = createMockIpc();
    await expect(backend.execute(args("http://mock.invalid/mock-error"))).rejects.toThrow(
      /simulated network failure/,
    );
    await expect(backend.execute(args("mock://error"))).rejects.toThrow(
      /simulated network failure/,
    );
    await expect(backend.execute(args("mock://error/anything"))).rejects.toThrow(
      /simulated network failure/,
    );
  });

  it("exports the bundle-inspection marker", () => {
    expect(RADOME_MOCK_MARKER).toBe("radome-mock-fixture");
  });
});

describe("createMockIpc environments", () => {
  it("loads default layered environments with activeEnv dev", async () => {
    const backend = createMockIpc();
    const dto = await backend.loadWorkspaceEnvironments();
    expect(dto.activeEnv).toBe("dev");
    expect(dto.environments.map((e) => e.name)).toEqual(["base", "dev", "staging", "prod"]);
    expect(dto.environments.find((e) => e.name === "dev")).toEqual({
      name: "dev",
      fileName: "dev.yaml",
      variables: { BASE_URL: "http://mock.invalid" },
    });
    expect(dto.environments.find((e) => e.name === "base")?.variables).toEqual({
      BASE_URL: "https://api.example.invalid",
      API_VERSION: "v1",
    });
  });

  it("saves environments with name/key/size validation and persists them on reload", async () => {
    const backend = createMockIpc();
    const saved = await backend.saveWorkspaceEnvironment(" qa ", {
      " QA_FLAG ": "1",
      EMPTY: "",
    });
    expect(saved).toEqual({
      name: "qa",
      fileName: "qa.yaml",
      variables: { QA_FLAG: "1", EMPTY: "" },
    });
    const dto = await backend.loadWorkspaceEnvironments();
    expect(dto.environments.map((e) => e.name)).toEqual(["base", "dev", "staging", "prod", "qa"]);
    expect(dto.environments.find((e) => e.name === "qa")).toEqual(saved);

    await expect(backend.saveWorkspaceEnvironment("../evil", {})).rejects.toThrow(
      /Invalid environment name/,
    );
    await expect(backend.saveWorkspaceEnvironment("a".repeat(33), {})).rejects.toThrow(
      /Invalid environment name/,
    );
    await expect(backend.saveWorkspaceEnvironment("qa", { "  ": "x" })).rejects.toThrow(
      /must not be empty/,
    );
    await expect(backend.saveWorkspaceEnvironment("qa", { "BAD\nKEY": "x" })).rejects.toThrow(
      /control characters/,
    );
    await expect(
      backend.saveWorkspaceEnvironment("qa", { ["K".repeat(129)]: "x" }),
    ).rejects.toThrow(/exceeds 128/);
    await expect(
      backend.saveWorkspaceEnvironment("qa", { A: "1", "A ": "2" }),
    ).rejects.toThrow(/Duplicate environment variable key "A"/);

    const tooMany: Record<string, string> = {};
    for (let i = 0; i < 513; i += 1) {
      tooMany[`K${i}`] = "v";
    }
    await expect(backend.saveWorkspaceEnvironment("qa", tooMany)).rejects.toThrow(
      /Too many environment variables/,
    );
    await expect(
      backend.saveWorkspaceEnvironment("qa", { BIG: "x".repeat(256 * 1024 + 1) }),
    ).rejects.toThrow(/256 KiB/);

    // Failed saves never overwrite the previously stored layer.
    expect((await backend.loadWorkspaceEnvironments()).environments.find((e) => e.name === "qa")).toEqual(
      saved,
    );
  });

  it("switches the active environment even without an environment file", async () => {
    const backend = createMockIpc();
    const switched = await backend.setActiveEnvironment(" custom ");
    expect(switched.activeEnv).toBe("custom");
    expect(switched.environments.some((e) => e.name === "custom")).toBe(false);

    const reloaded = await backend.loadWorkspaceEnvironments();
    expect(reloaded.activeEnv).toBe("custom");
    await expect(backend.setActiveEnvironment("../x")).rejects.toThrow(
      /Invalid environment name/,
    );
  });
});

describe("createMockIpc team vault", () => {
  it("supports create, set, list (masked), lock, unlock and delete flows", async () => {
    const backend = createMockIpc();
    const initial = await backend.teamVaultStatus();
    expect(initial).toEqual({
      exists: false,
      unlocked: false,
      path: ".radome/secrets.vault.enc",
      secretNames: [],
    });
    await expect(backend.teamVaultList()).rejects.toThrow("team vault is locked");
    await expect(backend.teamVaultSetSecret("KEY", "value")).rejects.toThrow(
      "team vault is locked",
    );
    await expect(backend.teamVaultDeleteSecret("KEY")).rejects.toThrow("team vault is locked");
    await expect(backend.teamVaultUnlock("whatever")).rejects.toThrow("team vault does not exist");

    await expect(backend.teamVaultCreate("")).rejects.toThrow("passphrase is required");
    const created = await backend.teamVaultCreate("correct-horse");
    expect(created).toEqual({
      exists: true,
      unlocked: true,
      path: ".radome/secrets.vault.enc",
      secretNames: [],
    });
    await expect(backend.teamVaultCreate("again")).rejects.toThrow("team vault already exists");

    await expect(backend.teamVaultSetSecret("  ", "v")).rejects.toThrow("Secret name is required");
    const alpha = await backend.teamVaultSetSecret("ALPHA", "secret-alpha-9876");
    expect(alpha).toEqual({ name: "ALPHA", maskedPreview: "••••••••9876", updatedAt: "" });
    const beta = await backend.teamVaultSetSecret("BETA", "secret-beta-1234");
    expect(beta).toEqual({ name: "BETA", maskedPreview: "••••••••1234", updatedAt: "" });
    await expect(backend.teamVaultList()).resolves.toEqual([alpha, beta]);
    let status = await backend.teamVaultStatus();
    expect(status.secretNames).toEqual(["ALPHA", "BETA"]);

    const locked = await backend.teamVaultLock();
    expect(locked.unlocked).toBe(false);
    expect(locked.secretNames).toEqual([]);
    await expect(backend.teamVaultList()).rejects.toThrow("team vault is locked");

    await expect(backend.teamVaultUnlock("wrong")).rejects.toThrow(
      "invalid passphrase or corrupted vault",
    );
    expect((await backend.teamVaultStatus()).unlocked).toBe(false);

    const unlocked = await backend.teamVaultUnlock("correct-horse");
    expect(unlocked.unlocked).toBe(true);
    expect(unlocked.secretNames).toEqual(["ALPHA", "BETA"]);
    await expect(backend.teamVaultList()).resolves.toEqual([alpha, beta]);

    await backend.teamVaultDeleteSecret("ALPHA");
    await expect(backend.teamVaultList()).resolves.toEqual([beta]);
    await backend.teamVaultDeleteSecret("MISSING");
    await expect(backend.teamVaultList()).resolves.toEqual([beta]);

    const betaUpdated = await backend.teamVaultSetSecret("BETA", "updated-value-0000");
    expect(betaUpdated.maskedPreview).toBe("••••••••0000");
    await expect(backend.teamVaultList()).resolves.toEqual([betaUpdated]);
  });

  it("masks short team secrets fully and keeps only the last 4 chars for long ones", async () => {
    const backend = createMockIpc();
    await backend.teamVaultCreate("passphrase");
    const short = await backend.teamVaultSetSecret("SHORT", "1234567");
    expect(short.maskedPreview).toBe("••••••••");
    const exact = await backend.teamVaultSetSecret("EXACT", "12345678");
    expect(exact.maskedPreview).toBe("••••••••5678");
    await backend.teamVaultSetSecret("ZERO", "");
    const listed = await backend.teamVaultList();
    expect(listed.map((entry) => [entry.name, entry.maskedPreview])).toEqual([
      ["EXACT", "••••••••5678"],
      ["SHORT", "••••••••"],
      ["ZERO", "••••••••"],
    ]);
  });
});

describe("createMockIpc team bundle", () => {
  it("exports bundles, requires the vault when requested, and validates paths", async () => {
    const backend = createMockIpc();
    const plain = await backend.exportTeamBundle({
      outputPath: "/tmp/team.json",
      includeVault: false,
    });
    expect(plain.path).toBe("/tmp/team.json");
    expect(plain.fileCount).toBe(6);
    expect(plain.includedVault).toBe(false);
    expect(plain.vaultImported).toBe(false);
    expect(plain.vaultSkippedExisting).toBe(false);
    expect(plain.bytes).toBeGreaterThan(0);

    await expect(
      backend.exportTeamBundle({ outputPath: "/tmp/team.json", includeVault: true }),
    ).rejects.toThrow(/team vault does not exist/);

    await backend.teamVaultCreate("bundle-pass");
    const withVault = await backend.exportTeamBundle({
      outputPath: "/tmp/team-with-vault.json",
      includeVault: true,
    });
    expect(withVault.includedVault).toBe(true);
    expect(withVault.fileCount).toBe(6);

    await expect(
      backend.exportTeamBundle({ outputPath: "   ", includeVault: false }),
    ).rejects.toThrow("outputPath is required");
    await expect(
      backend.exportTeamBundle({ outputPath: "/tmp/dir/", includeVault: false }),
    ).rejects.toThrow(/not a directory/);
    await expect(
      backend.exportTeamBundle({ outputPath: "/tmp/mock-error.json", includeVault: false }),
    ).rejects.toThrow(/failed to write team bundle/);
  });

  it("imports bundles with vault skip/overwrite semantics and validates input paths", async () => {
    const backend = createMockIpc();
    const plain = await backend.importTeamBundle({
      inputPath: "/tmp/team.json",
      includeVault: false,
      overwriteVault: false,
    });
    expect(plain).toMatchObject({
      path: "/tmp/team.json",
      fileCount: 6,
      includedVault: false,
      vaultImported: false,
      vaultSkippedExisting: false,
    });
    expect(plain.bytes).toBeGreaterThan(0);

    const firstVaultImport = await backend.importTeamBundle({
      inputPath: "/tmp/team.json",
      includeVault: true,
      overwriteVault: false,
    });
    expect(firstVaultImport).toMatchObject({
      includedVault: true,
      vaultImported: true,
      vaultSkippedExisting: false,
    });
    let status = await backend.teamVaultStatus();
    expect(status.exists).toBe(true);
    expect(status.unlocked).toBe(false);
    expect(status.secretNames).toEqual([]);
    await expect(backend.teamVaultUnlock("any")).rejects.toThrow(
      "invalid passphrase or corrupted vault",
    );

    const skipped = await backend.importTeamBundle({
      inputPath: "/tmp/team.json",
      includeVault: true,
      overwriteVault: false,
    });
    expect(skipped).toMatchObject({
      includedVault: true,
      vaultImported: false,
      vaultSkippedExisting: true,
    });

    const overwritten = await backend.importTeamBundle({
      inputPath: "/tmp/team.json",
      includeVault: true,
      overwriteVault: true,
    });
    expect(overwritten).toMatchObject({
      includedVault: true,
      vaultImported: true,
      vaultSkippedExisting: false,
    });
    status = await backend.teamVaultStatus();
    expect(status.unlocked).toBe(false);

    await expect(
      backend.importTeamBundle({ inputPath: "  ", includeVault: false, overwriteVault: false }),
    ).rejects.toThrow("inputPath is required");
    await expect(
      backend.importTeamBundle({
        inputPath: "/tmp/folder/",
        includeVault: false,
        overwriteVault: false,
      }),
    ).rejects.toThrow(/not a directory/);
    await expect(
      backend.importTeamBundle({
        inputPath: "/tmp/missing-bundle.json",
        includeVault: false,
        overwriteVault: false,
      }),
    ).rejects.toThrow(/team bundle not found/);
    await expect(
      backend.importTeamBundle({
        inputPath: "/tmp/mock-error.json",
        includeVault: false,
        overwriteVault: false,
      }),
    ).rejects.toThrow(/team bundle not found/);
  });
});

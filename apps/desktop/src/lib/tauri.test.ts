// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const invokeMock = vi.hoisted(() => vi.fn());

vi.mock("@tauri-apps/api/core", () => ({ invoke: invokeMock }));

import {
  decodePayloadText,
  executeHttpRequest,
  exportTeamBundle,
  fetchPayloadLines,
  importTeamBundle,
  isTauriRuntime,
  loadWorkspaceEnvironments,
  saveWorkspaceEnvironment,
  setActiveEnvironment,
  shouldUseMockIpc,
  teamVaultCreate,
  teamVaultDeleteSecret,
  teamVaultList,
  teamVaultLock,
  teamVaultSetSecret,
  teamVaultStatus,
  teamVaultUnlock,
  type EnvironmentDto,
  type ExecuteHttpArgs,
  type ExecutionSummary,
  type TeamBundleSummary,
  type TeamVaultStatus,
  type VaultSecretEntry,
  type WorkspaceEnvironmentsDto,
} from "./tauri";

type TauriWindow = Window & {
  __TAURI_INTERNALS__?: unknown;
  __TAURI__?: unknown;
};

function resetTauriGlobals(): void {
  const w = window as unknown as TauriWindow;
  delete w.__TAURI_INTERNALS__;
  delete w.__TAURI__;
}

function setTauriRuntime(): void {
  (window as unknown as TauriWindow).__TAURI_INTERNALS__ = {};
}

function sampleSummary(overrides: Partial<ExecutionSummary> = {}): ExecutionSummary {
  return {
    executionId: "exec-1",
    status: 200,
    finalUrl: "https://example.test/users",
    headers: [["content-type", "application/json"]],
    totalBytes: 11,
    totalLines: 1,
    sha256Hex: "0".repeat(64),
    timing: { ttfb_ms: 1, download_ms: 2, total_ms: 3, redirects_followed: 0 },
    isSpilled: false,
    previewText: '{"ok":true}',
    ...overrides,
  };
}

const sampleArgs: ExecuteHttpArgs = {
  method: "GET",
  url: "https://example.test/users",
  headers: [["accept", "application/json"]],
  body: null,
};

beforeEach(() => {
  invokeMock.mockReset();
  resetTauriGlobals();
});

afterEach(() => {
  vi.unstubAllEnvs();
  resetTauriGlobals();
});

describe("shouldUseMockIpc", () => {
  it("enables mock only in dev without a Tauri runtime", () => {
    expect(shouldUseMockIpc({ dev: true }, false)).toBe(true);
    expect(shouldUseMockIpc({ dev: true }, true)).toBe(false);
    expect(shouldUseMockIpc({ dev: false }, false)).toBe(false);
    expect(shouldUseMockIpc({ dev: false, mockFlag: "1" }, false)).toBe(false);
    expect(shouldUseMockIpc({ dev: false, mockFlag: "1" }, true)).toBe(false);
  });

  it("honors the mock flag case-insensitively in dev", () => {
    for (const truthy of ["1", "true", "TRUE", " yes ", "On"]) {
      expect(shouldUseMockIpc({ dev: true, mockFlag: truthy }, false)).toBe(true);
    }
    for (const falsy of ["0", "false", "FALSE", " no ", "Off"]) {
      expect(shouldUseMockIpc({ dev: true, mockFlag: falsy }, false)).toBe(false);
    }
    expect(shouldUseMockIpc({ dev: true, mockFlag: "" }, false)).toBe(true);
    expect(shouldUseMockIpc({ dev: true, mockFlag: "1" }, true)).toBe(false);
  });
});

describe("decodePayloadText", () => {
  it("decodes ArrayBuffer payloads", () => {
    const bytes = new Uint8Array([0x68, 0x69, 0x0a]);
    expect(decodePayloadText(bytes.buffer)).toBe("hi\n");
  });

  it("decodes Uint8Array views", () => {
    expect(decodePayloadText(new Uint8Array([0x61, 0x0a, 0x62]))).toBe("a\nb");
  });

  it("respects byteOffset and byteLength of TypedArray and DataView views", () => {
    const backing = new Uint8Array([0x00, 0x00, 0x68, 0x69, 0x21, 0x00]).buffer;
    const subarray = new Uint8Array(backing, 2, 3);
    expect(subarray.byteOffset).toBe(2);
    expect(decodePayloadText(subarray)).toBe("hi!");
    expect(decodePayloadText(new DataView(backing, 2, 2))).toBe("hi");
  });

  it("decodes number[] byte arrays", () => {
    expect(decodePayloadText([0x61, 0x0a, 0x62])).toBe("a\nb");
    expect(decodePayloadText([])).toBe("");
  });

  it("decodes UTF-8 multibyte text", () => {
    expect(decodePayloadText([0x68, 0xc3, 0xa9, 0x0a])).toBe("hé\n");
    expect(decodePayloadText(new Uint8Array([0xe6, 0x97, 0xa5, 0x00, 0xf0, 0x9f, 0x9a, 0x80]))).toBe(
      "日\u0000🚀",
    );
  });

  it("throws TypeError for unsupported payload representations", () => {
    expect(() => decodePayloadText(null)).toThrow(TypeError);
    expect(() => decodePayloadText(undefined)).toThrow(TypeError);
    expect(() => decodePayloadText("text")).toThrow(TypeError);
    expect(() => decodePayloadText({})).toThrow(TypeError);
    expect(() => decodePayloadText(42)).toThrow(TypeError);
    expect(() => decodePayloadText([1, "x"])).toThrow(TypeError);
  });
});

describe("isTauriRuntime", () => {
  it("detects Tauri runtime globals on window", () => {
    expect(isTauriRuntime()).toBe(false);
    (window as unknown as TauriWindow).__TAURI__ = {};
    expect(isTauriRuntime()).toBe(true);
    delete (window as unknown as TauriWindow).__TAURI__;
    setTauriRuntime();
    expect(isTauriRuntime()).toBe(true);
  });
});

describe("executeHttpRequest", () => {
  it("forwards args to Tauri invoke when running inside Tauri", async () => {
    setTauriRuntime();
    const result = sampleSummary();
    invokeMock.mockResolvedValue(result);
    await expect(executeHttpRequest(sampleArgs)).resolves.toEqual(result);
    expect(invokeMock).toHaveBeenCalledTimes(1);
    expect(invokeMock).toHaveBeenCalledWith("execute_http_request", { args: sampleArgs });
  });

  it("uses the dev mock backend in a browser without Tauri", async () => {
    const result = await executeHttpRequest({
      method: "GET",
      url: "http://mock.invalid/users",
      headers: [],
      body: null,
    });
    expect(result.status).toBe(200);
    expect(result.headers).toContainEqual(["x-radome-mock", "radome-mock-fixture"]);
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it("falls back to Tauri invoke when the dev mock flag is disabled", async () => {
    vi.stubEnv("VITE_RADOME_MOCK", "0");
    const result = sampleSummary();
    invokeMock.mockResolvedValue(result);
    await expect(executeHttpRequest(sampleArgs)).resolves.toEqual(result);
    expect(invokeMock).toHaveBeenCalledWith("execute_http_request", { args: sampleArgs });
  });
});

describe("fetchPayloadLines", () => {
  it("forwards range args to Tauri invoke and decodes raw ArrayBuffer bytes", async () => {
    setTauriRuntime();
    const bytes = new Uint8Array([
      0x6c, 0x69, 0x6e, 0x65, 0x2d, 0x31, 0x0a, 0x6c, 0x69, 0x6e, 0x65, 0x2d, 0x32, 0x0a,
    ]);
    invokeMock.mockResolvedValue(bytes.buffer);
    await expect(fetchPayloadLines("exec-1", 0, 200)).resolves.toBe("line-1\nline-2\n");
    expect(invokeMock).toHaveBeenCalledWith("read_payload_lines", {
      executionId: "exec-1",
      startLine: 0,
      count: 200,
    });
  });

  it("decodes Uint8Array and number[] results from invoke", async () => {
    setTauriRuntime();
    invokeMock.mockResolvedValueOnce(new Uint8Array([0x68, 0x69, 0x0a]));
    await expect(fetchPayloadLines("exec-1", 200, 200)).resolves.toBe("hi\n");
    invokeMock.mockResolvedValueOnce([0x6f, 0x6b, 0x0a]);
    await expect(fetchPayloadLines("exec-1", 400, 200)).resolves.toBe("ok\n");
  });

  it("uses the dev mock backend for unknown executions in a browser without Tauri", async () => {
    await expect(fetchPayloadLines("missing-exec", 0, 10)).rejects.toThrow(
      "mock: unknown execution missing-exec",
    );
    expect(invokeMock).not.toHaveBeenCalled();
  });
});

describe("environment, team vault and team bundle wrappers", () => {
  it("invokes the 12 new Tauri commands with the architect §3.6 argument shapes", async () => {
    setTauriRuntime();
    const envs: WorkspaceEnvironmentsDto = {
      activeEnv: "dev",
      environments: [{ name: "dev", fileName: "dev.yaml", variables: { BASE: "1" } }],
    };
    const envDto: EnvironmentDto = { name: "dev", fileName: "dev.yaml", variables: { A: "1" } };
    const vault: TeamVaultStatus = {
      exists: true,
      unlocked: false,
      path: ".radome/secrets.vault.enc",
      secretNames: [],
    };
    const entry: VaultSecretEntry = {
      name: "TEAM_KEY",
      maskedPreview: "••••••••1234",
      updatedAt: "",
    };
    const bundleSummary: TeamBundleSummary = {
      path: "/tmp/bundle.json",
      fileCount: 3,
      includedVault: false,
      vaultImported: false,
      vaultSkippedExisting: false,
      bytes: 321,
    };

    invokeMock.mockResolvedValueOnce(envs);
    await expect(loadWorkspaceEnvironments()).resolves.toEqual(envs);
    expect(invokeMock).toHaveBeenLastCalledWith("load_workspace_environments");

    invokeMock.mockResolvedValueOnce(envDto);
    await expect(saveWorkspaceEnvironment("dev", { A: "1" })).resolves.toEqual(envDto);
    expect(invokeMock).toHaveBeenLastCalledWith("save_workspace_environment", {
      name: "dev",
      variables: { A: "1" },
    });

    invokeMock.mockResolvedValueOnce(envs);
    await expect(setActiveEnvironment("staging")).resolves.toEqual(envs);
    expect(invokeMock).toHaveBeenLastCalledWith("set_active_environment", { name: "staging" });

    invokeMock.mockResolvedValueOnce(vault);
    await expect(teamVaultStatus()).resolves.toEqual(vault);
    expect(invokeMock).toHaveBeenLastCalledWith("team_vault_status");

    invokeMock.mockResolvedValueOnce(vault);
    await expect(teamVaultCreate("pass-1")).resolves.toEqual(vault);
    expect(invokeMock).toHaveBeenLastCalledWith("team_vault_create", { passphrase: "pass-1" });

    invokeMock.mockResolvedValueOnce(vault);
    await expect(teamVaultUnlock("pass-1")).resolves.toEqual(vault);
    expect(invokeMock).toHaveBeenLastCalledWith("team_vault_unlock", { passphrase: "pass-1" });

    invokeMock.mockResolvedValueOnce(vault);
    await expect(teamVaultLock()).resolves.toEqual(vault);
    expect(invokeMock).toHaveBeenLastCalledWith("team_vault_lock");

    invokeMock.mockResolvedValueOnce([entry]);
    await expect(teamVaultList()).resolves.toEqual([entry]);
    expect(invokeMock).toHaveBeenLastCalledWith("team_vault_list");

    invokeMock.mockResolvedValueOnce(entry);
    await expect(teamVaultSetSecret("TEAM_KEY", "val")).resolves.toEqual(entry);
    expect(invokeMock).toHaveBeenLastCalledWith("team_vault_set_secret", {
      name: "TEAM_KEY",
      value: "val",
    });

    invokeMock.mockResolvedValueOnce(undefined);
    await expect(teamVaultDeleteSecret("TEAM_KEY")).resolves.toBeUndefined();
    expect(invokeMock).toHaveBeenLastCalledWith("team_vault_delete_secret", {
      name: "TEAM_KEY",
    });

    invokeMock.mockResolvedValueOnce(bundleSummary);
    await expect(
      exportTeamBundle({ outputPath: "/tmp/bundle.json", includeVault: true }),
    ).resolves.toEqual(bundleSummary);
    expect(invokeMock).toHaveBeenLastCalledWith("export_team_bundle", {
      args: { outputPath: "/tmp/bundle.json", includeVault: true },
    });

    invokeMock.mockResolvedValueOnce({ ...bundleSummary, vaultImported: true });
    await expect(
      importTeamBundle({ inputPath: "/tmp/bundle.json", includeVault: true, overwriteVault: true }),
    ).resolves.toMatchObject({ vaultImported: true });
    expect(invokeMock).toHaveBeenLastCalledWith("import_team_bundle", {
      args: { inputPath: "/tmp/bundle.json", includeVault: true, overwriteVault: true },
    });

    expect(invokeMock).toHaveBeenCalledTimes(12);
  });

  it("routes the new wrappers to the dev mock backend in a browser without Tauri", async () => {
    const envs = await loadWorkspaceEnvironments();
    expect(envs.activeEnv).toBe("dev");
    expect(envs.environments.map((e) => e.name)).toEqual(["base", "dev", "staging", "prod"]);

    const saved = await saveWorkspaceEnvironment("qa", { QA_FLAG: "1" });
    expect(saved).toEqual({ name: "qa", fileName: "qa.yaml", variables: { QA_FLAG: "1" } });
    const active = await setActiveEnvironment("qa");
    expect(active.activeEnv).toBe("qa");
    expect(active.environments.some((e) => e.name === "qa")).toBe(true);

    const initialStatus = await teamVaultStatus();
    expect(initialStatus.exists).toBe(false);
    expect(initialStatus.unlocked).toBe(false);
    const created = await teamVaultCreate("mock-passphrase");
    expect(created).toMatchObject({ exists: true, unlocked: true });
    const entry = await teamVaultSetSecret("MOCK_TEAM_KEY", "value-1234");
    expect(entry).toEqual({
      name: "MOCK_TEAM_KEY",
      maskedPreview: "••••••••1234",
      updatedAt: "",
    });
    await expect(teamVaultList()).resolves.toEqual([entry]);
    await teamVaultDeleteSecret("MOCK_TEAM_KEY");
    await expect(teamVaultList()).resolves.toEqual([]);
    await teamVaultLock();
    const unlocked = await teamVaultUnlock("mock-passphrase");
    expect(unlocked.unlocked).toBe(true);
    const locked = await teamVaultLock();
    expect(locked.unlocked).toBe(false);

    const exported = await exportTeamBundle({
      outputPath: "/tmp/mock-bundle.json",
      includeVault: false,
    });
    expect(exported).toMatchObject({
      path: "/tmp/mock-bundle.json",
      includedVault: false,
      vaultImported: false,
    });
    const imported = await importTeamBundle({
      inputPath: "/tmp/mock-bundle.json",
      includeVault: false,
      overwriteVault: false,
    });
    expect(imported).toMatchObject({ path: "/tmp/mock-bundle.json", includedVault: false });
    expect(invokeMock).not.toHaveBeenCalled();
  });
});

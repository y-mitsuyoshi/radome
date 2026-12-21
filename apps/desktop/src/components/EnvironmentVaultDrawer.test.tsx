// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const api = vi.hoisted(() => ({
  deleteVaultSecret: vi.fn(),
  exportTeamBundle: vi.fn(),
  gitWorkspaceStatus: vi.fn(),
  importCollection: vi.fn(),
  importTeamBundle: vi.fn(),
  initRadomeWorkspace: vi.fn(),
  lintOpenApiSpec: vi.fn(),
  listVaultSecrets: vi.fn(),
  listWorkspaceTree: vi.fn(),
  loadWorkspaceEnvironments: vi.fn(),
  openRadomeWorkspace: vi.fn(),
  previewAiScrub: vi.fn(),
  revealVaultSecret: vi.fn(),
  saveWorkspaceEnvironment: vi.fn(),
  sendScrubbedAiPrompt: vi.fn(),
  setActiveEnvironment: vi.fn(),
  setVaultSecret: vi.fn(),
  startMockServer: vi.fn(),
  stopMockServer: vi.fn(),
  teamVaultCreate: vi.fn(),
  teamVaultDeleteSecret: vi.fn(),
  teamVaultList: vi.fn(),
  teamVaultLock: vi.fn(),
  teamVaultSetSecret: vi.fn(),
  teamVaultStatus: vi.fn(),
  teamVaultUnlock: vi.fn(),
}));

vi.mock("../lib/tauri", () => api);

import { EnvironmentVaultDrawer } from "./EnvironmentVaultDrawer";
import { useWorkspaceStore } from "../store/useWorkspaceStore";
import type {
  EnvironmentDto,
  TeamBundleSummary,
  TeamVaultStatus,
  VaultSecretEntry,
  WorkspaceEnvironmentsDto,
} from "../lib/types";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let mounted: Array<{ root: Root; container: HTMLDivElement }> = [];

function envDto(name: string, variables: Record<string, string>): EnvironmentDto {
  return { name, fileName: `${name}.yaml`, variables };
}

function sampleEnvs(): EnvironmentDto[] {
  return [
    envDto("base", { BASE_URL: "https://base.example.invalid", API_VERSION: "v1" }),
    envDto("dev", { BASE_URL: "http://dev.example.invalid" }),
    envDto("staging", { BASE_URL: "https://staging.example.invalid" }),
    envDto("prod", { BASE_URL: "https://prod.example.invalid" }),
    envDto("qa", { BASE_URL: "https://qa.example.invalid" }),
  ];
}

function envsDto(
  activeEnv = "dev",
  environments = sampleEnvs(),
): WorkspaceEnvironmentsDto {
  return { activeEnv, environments };
}

function defaultEnvRows() {
  return [
    { id: "env-base-0", key: "BASE_URL", value: "https://base.example.invalid", layer: "base", enabled: true },
    { id: "env-base-1", key: "API_VERSION", value: "v1", layer: "base", enabled: true },
    { id: "env-dev-0", key: "BASE_URL", value: "http://dev.example.invalid", layer: "dev", enabled: true },
    { id: "env-staging-0", key: "BASE_URL", value: "https://staging.example.invalid", layer: "staging", enabled: true },
    { id: "env-prod-0", key: "BASE_URL", value: "https://prod.example.invalid", layer: "prod", enabled: true },
    { id: "env-qa-0", key: "BASE_URL", value: "https://qa.example.invalid", layer: "qa", enabled: true },
  ];
}

function vaultStatus(overrides: Partial<TeamVaultStatus> = {}): TeamVaultStatus {
  return {
    exists: false,
    unlocked: false,
    path: ".radome/secrets.vault.enc",
    secretNames: [],
    ...overrides,
  };
}

function secretEntry(name: string, maskedPreview = "••••••••1234"): VaultSecretEntry {
  return { name, maskedPreview, updatedAt: "" };
}

function bundleSummary(overrides: Partial<TeamBundleSummary> = {}): TeamBundleSummary {
  return {
    path: "/tmp/team.radome.json",
    fileCount: 6,
    includedVault: false,
    vaultImported: false,
    vaultSkippedExisting: false,
    bytes: 1234,
    ...overrides,
  };
}

function mountDrawer(): HTMLDivElement {
  const container = document.createElement("div");
  document.body.appendChild(container);
  const root = createRoot(container);
  act(() => {
    root.render(<EnvironmentVaultDrawer />);
  });
  mounted.push({ root, container });
  return container;
}

async function flushAsync(): Promise<void> {
  await act(async () => {
    for (let i = 0; i < 8; i += 1) {
      await Promise.resolve();
    }
  });
}

function findButton(container: HTMLElement, text: string, exact = false): HTMLButtonElement {
  const btn = Array.from(container.querySelectorAll("button")).find((el) => {
    const content = (el.textContent ?? "").trim();
    return exact ? content === text : content.includes(text);
  });
  if (!btn) {
    throw new Error(`Button "${text}" not found`);
  }
  return btn;
}

function setInputValue(input: HTMLInputElement | HTMLTextAreaElement, value: string): void {
  const proto =
    input instanceof HTMLTextAreaElement
      ? HTMLTextAreaElement.prototype
      : HTMLInputElement.prototype;
  const setter = Object.getOwnPropertyDescriptor(proto, "value")?.set;
  setter?.call(input, value);
  input.dispatchEvent(new Event("input", { bubbles: true }));
  input.dispatchEvent(new Event("change", { bubbles: true }));
}

function setSelectValue(select: HTMLSelectElement, value: string): void {
  const setter = Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, "value")?.set;
  setter?.call(select, value);
  select.dispatchEvent(new Event("change", { bubbles: true }));
}

function queryInput(container: HTMLElement, ariaLabel: string): HTMLInputElement {
  const el = container.querySelector(`[aria-label="${ariaLabel}"]`);
  if (!el) {
    throw new Error(`Input "${ariaLabel}" not found`);
  }
  return el as HTMLInputElement;
}

beforeEach(() => {
  for (const fn of Object.values(api)) {
    fn.mockReset();
  }
  api.listVaultSecrets.mockResolvedValue([secretEntry("API_TOKEN", "••••••••9876")]);
  api.teamVaultStatus.mockResolvedValue(vaultStatus());
  api.teamVaultList.mockResolvedValue([]);
  useWorkspaceStore.setState({
    workspace: {
      schema_version: 1,
      id: "ws_test",
      name: "test-workspace",
      ai_policy: "local_only",
      path: "./test",
    },
    activeEnv: "dev",
    environments: sampleEnvs(),
    envVariables: defaultEnvRows(),
    envDirty: false,
    envBusy: false,
    envError: null,
    vaultSecrets: [],
    revealedSecrets: {},
    vaultError: null,
    teamVault: vaultStatus(),
    teamVaultSecrets: [],
    teamVaultError: null,
    bundleBusy: false,
    bundleMessage: null,
    bundleError: null,
    envDrawerOpen: true,
  });
});

afterEach(() => {
  for (const entry of mounted) {
    act(() => {
      entry.root.unmount();
    });
    entry.container.remove();
  }
  mounted = [];
});

describe("EnvironmentVaultDrawer — environments", () => {
  it("wires the active environment selector to setActiveEnvironment with rollback on error", async () => {
    const container = mountDrawer();
    await flushAsync();

    const select = queryInput(container, "Active environment layer") as unknown as HTMLSelectElement;
    expect(select.tagName).toBe("SELECT");
    expect(Array.from(select.options).map((o) => o.value)).toEqual([
      "base",
      "dev",
      "staging",
      "prod",
      "qa",
    ]);

    api.setActiveEnvironment.mockRejectedValueOnce(new Error("no workspace is open"));
    act(() => {
      setSelectValue(select, "staging");
    });
    await flushAsync();

    expect(api.setActiveEnvironment).toHaveBeenLastCalledWith("staging");
    expect(useWorkspaceStore.getState().activeEnv).toBe("dev");
    expect(select.value).toBe("dev");
    expect(container.querySelector('[data-testid="env-error"]')?.textContent).toContain(
      "no workspace is open",
    );

    api.setActiveEnvironment.mockResolvedValueOnce(envsDto("staging"));
    act(() => {
      setSelectValue(select, "staging");
    });
    await flushAsync();

    expect(api.setActiveEnvironment).toHaveBeenLastCalledWith("staging");
    expect(useWorkspaceStore.getState().activeEnv).toBe("staging");
    expect(select.value).toBe("staging");
    expect(container.querySelector('[data-testid="env-error"]')).toBeNull();
  });

  it("marks edits dirty and saves the edited layer with busy state feedback", async () => {
    const container = mountDrawer();
    await flushAsync();

    expect(container.querySelector('[data-testid="env-dirty-indicator"]')).toBeNull();

    // Switch the edit layer to "dev" and edit its BASE_URL row.
    act(() => {
      findButton(container, "dev", true).click();
    });
    const valueInputs = Array.from(
      container.querySelectorAll('[aria-label="Variable value"]'),
    ) as HTMLInputElement[];
    expect(valueInputs).toHaveLength(1);
    act(() => {
      setInputValue(valueInputs[0] as HTMLInputElement, "http://changed.example.invalid");
    });
    expect(container.querySelector('[data-testid="env-dirty-indicator"]')?.textContent).toContain(
      "Unsaved changes",
    );

    act(() => {
      findButton(container, "+ Add Variable", true).click();
    });
    const keyInputs = Array.from(
      container.querySelectorAll('[aria-label="Variable key"]'),
    ) as HTMLInputElement[];
    const allValueInputs = Array.from(
      container.querySelectorAll('[aria-label="Variable value"]'),
    ) as HTMLInputElement[];
    expect(keyInputs).toHaveLength(2);
    act(() => {
      setInputValue(keyInputs[1] as HTMLInputElement, "NEW_KEY");
      setInputValue(allValueInputs[1] as HTMLInputElement, "new-value");
    });

    let resolveSave: (dto: EnvironmentDto) => void = () => {};
    api.saveWorkspaceEnvironment.mockImplementationOnce(
      () =>
        new Promise<EnvironmentDto>((resolve) => {
          resolveSave = resolve;
        }),
    );

    act(() => {
      findButton(container, "Save layer", true).click();
    });
    expect(api.saveWorkspaceEnvironment).toHaveBeenCalledWith("dev", {
      BASE_URL: "http://changed.example.invalid",
      NEW_KEY: "new-value",
    });
    expect(container.querySelector('[aria-busy="true"]')).not.toBeNull();
    expect(findButton(container, "Save layer", true).disabled).toBe(true);

    await act(async () => {
      resolveSave(
        envDto("dev", {
          BASE_URL: "http://changed.example.invalid",
          NEW_KEY: "new-value",
        }),
      );
      await Promise.resolve();
      await Promise.resolve();
    });
    await flushAsync();

    expect(container.querySelector('[aria-busy="true"]')).toBeNull();
    expect(container.querySelector('[data-testid="env-dirty-indicator"]')).toBeNull();
    const state = useWorkspaceStore.getState();
    expect(state.envDirty).toBe(false);
    expect(state.envVariables.filter((v) => v.layer === "dev")).toEqual([
      {
        id: "env-dev-0",
        key: "BASE_URL",
        value: "http://changed.example.invalid",
        layer: "dev",
        enabled: true,
      },
      { id: "env-dev-1", key: "NEW_KEY", value: "new-value", layer: "dev", enabled: true },
    ]);
  });

  it("adds a new environment on success and surfaces store errors", async () => {
    const container = mountDrawer();
    await flushAsync();

    api.saveWorkspaceEnvironment.mockResolvedValueOnce(envDto("sandbox", {}));
    const nameInput = queryInput(container, "New environment name");
    act(() => {
      setInputValue(nameInput, "sandbox");
    });
    await act(async () => {
      findButton(container, "Add environment", true).click();
      await Promise.resolve();
      await Promise.resolve();
    });
    await flushAsync();

    expect(api.saveWorkspaceEnvironment).toHaveBeenLastCalledWith("sandbox", {});
    expect(useWorkspaceStore.getState().environments.map((e) => e.name)).toContain("sandbox");
    expect(nameInput.value).toBe("");
    expect(findButton(container, "sandbox", true)).not.toBeNull();
    expect(container.textContent).toContain("No variables in layer");

    api.saveWorkspaceEnvironment.mockRejectedValueOnce(new Error("no workspace is open"));
    act(() => {
      setInputValue(nameInput, "qa2");
    });
    await act(async () => {
      findButton(container, "Add environment", true).click();
      await Promise.resolve();
      await Promise.resolve();
    });
    await flushAsync();

    expect(container.querySelector('[data-testid="env-error"]')?.textContent).toContain(
      "no workspace is open",
    );
    expect(useWorkspaceStore.getState().envError).toBe("no workspace is open");
  });
});

describe("EnvironmentVaultDrawer — local vault secrets", () => {
  it("keeps masked list, reveal/hide, add, and delete working", async () => {
    const container = mountDrawer();
    await flushAsync();

    act(() => {
      findButton(container, "Vault Secrets").click();
    });
    expect(container.textContent).toContain("API_TOKEN");
    expect(container.textContent).toContain("••••••••9876");
    expect(container.textContent).not.toContain("radome_demo_secret_token_9876");

    api.revealVaultSecret.mockResolvedValueOnce("radome_demo_secret_token_9876");
    await act(async () => {
      findButton(container, "Reveal", true).click();
      await Promise.resolve();
      await Promise.resolve();
    });
    await flushAsync();
    expect(container.textContent).toContain("radome_demo_secret_token_9876");
    expect(findButton(container, "Hide", true)).not.toBeNull();

    act(() => {
      findButton(container, "Hide", true).click();
    });
    expect(container.textContent).not.toContain("radome_demo_secret_token_9876");

    const nameInput = queryInput(container, "New secret name");
    const valueInput = queryInput(container, "New secret value");
    act(() => {
      setInputValue(nameInput, "NEW_SECRET");
      setInputValue(valueInput, "new-secret-value-9999");
    });
    api.setVaultSecret.mockResolvedValueOnce(secretEntry("NEW_SECRET", "••••••••9999"));
    api.listVaultSecrets.mockResolvedValue([
      secretEntry("API_TOKEN", "••••••••9876"),
      secretEntry("NEW_SECRET", "••••••••9999"),
    ]);
    await act(async () => {
      findButton(container, "Save", true).click();
      await Promise.resolve();
      await Promise.resolve();
    });
    await flushAsync();

    expect(api.setVaultSecret).toHaveBeenCalledWith("NEW_SECRET", "new-secret-value-9999");
    expect(container.textContent).toContain("NEW_SECRET");
    expect(container.textContent).not.toContain("new-secret-value-9999");
    expect(nameInput.value).toBe("");
    expect(valueInput.value).toBe("");

    api.deleteVaultSecret.mockResolvedValueOnce(undefined);
    api.listVaultSecrets.mockResolvedValue([secretEntry("NEW_SECRET", "••••••••9999")]);
    await act(async () => {
      findButton(container, "Delete", true).click();
      await Promise.resolve();
      await Promise.resolve();
    });
    await flushAsync();

    expect(api.deleteVaultSecret).toHaveBeenCalledWith("API_TOKEN");
    expect(container.textContent).not.toContain("API_TOKEN");
    expect(container.textContent).toContain("NEW_SECRET");
  });
});

describe("EnvironmentVaultDrawer — team vault", () => {
  it("creates the vault, adds/deletes secrets, locks, and never echoes secrets", async () => {
    const container = mountDrawer();
    await flushAsync();

    act(() => {
      findButton(container, "Team Vault", true).click();
    });

    expect(container.querySelector('[data-testid="team-vault-exists"]')?.textContent).toBe(
      "No vault file",
    );
    expect(container.querySelector('[data-testid="team-vault-lock-state"]')?.textContent).toBe(
      "Locked",
    );
    expect(container.textContent).toContain(".radome/secrets.vault.enc");

    const passInput = queryInput(container, "Team vault passphrase");
    expect(passInput.type).toBe("password");
    expect(passInput.getAttribute("autocomplete")).toBe("off");
    act(() => {
      setInputValue(passInput, "team-pass-123");
    });
    api.teamVaultCreate.mockResolvedValueOnce(
      vaultStatus({ exists: true, unlocked: true, secretNames: [] }),
    );
    api.teamVaultList.mockResolvedValue([]);
    await act(async () => {
      findButton(container, "Create", true).click();
      await Promise.resolve();
      await Promise.resolve();
    });
    await flushAsync();

    expect(api.teamVaultCreate).toHaveBeenCalledWith("team-pass-123");
    expect(container.querySelector('[data-testid="team-vault-exists"]')?.textContent).toBe(
      "Vault file exists",
    );
    expect(container.querySelector('[data-testid="team-vault-lock-state"]')?.textContent).toBe(
      "Unlocked",
    );
    expect(passInput.value).toBe("");
    expect(container.textContent).not.toContain("team-pass-123");
    expect(container.innerHTML).not.toContain("team-pass-123");

    // Locked-vault backend error surfaces and still clears the secret inputs.
    api.teamVaultSetSecret.mockRejectedValueOnce(new Error("team vault is locked"));
    const secretNameInput = queryInput(container, "New team secret name");
    const secretValueInput = queryInput(container, "New team secret value");
    expect(secretValueInput.type).toBe("password");
    expect(secretValueInput.getAttribute("autocomplete")).toBe("off");
    act(() => {
      setInputValue(secretNameInput, "TMP_SECRET");
      setInputValue(secretValueInput, "tmp-secret-value-0000");
    });
    await act(async () => {
      findButton(container, "Add team secret", true).click();
      await Promise.resolve();
      await Promise.resolve();
    });
    await flushAsync();

    expect(container.querySelector('[data-testid="team-vault-error"]')?.textContent).toContain(
      "team vault is locked",
    );
    expect(secretNameInput.value).toBe("");
    expect(secretValueInput.value).toBe("");
    expect(container.textContent).not.toContain("tmp-secret-value-0000");

    act(() => {
      setInputValue(secretNameInput, "TEAM_API_KEY");
      setInputValue(secretValueInput, "team-secret-value-4321");
    });
    api.teamVaultSetSecret.mockResolvedValueOnce(
      secretEntry("TEAM_API_KEY", "••••••••4321"),
    );
    await act(async () => {
      findButton(container, "Add team secret", true).click();
      await Promise.resolve();
      await Promise.resolve();
    });
    await flushAsync();

    expect(api.teamVaultSetSecret).toHaveBeenLastCalledWith(
      "TEAM_API_KEY",
      "team-secret-value-4321",
    );
    expect(container.querySelector('[data-testid="team-vault-error"]')).toBeNull();
    expect(container.textContent).toContain("TEAM_API_KEY");
    expect(container.textContent).toContain("••••••••4321");
    expect(container.textContent).not.toContain("team-secret-value-4321");
    expect(container.innerHTML).not.toContain("team-secret-value-4321");
    expect(secretNameInput.value).toBe("");
    expect(secretValueInput.value).toBe("");

    api.teamVaultDeleteSecret.mockResolvedValueOnce(undefined);
    const deleteBtn = container.querySelector(
      '[aria-label="Delete team secret TEAM_API_KEY"]',
    ) as HTMLButtonElement | null;
    expect(deleteBtn).not.toBeNull();
    await act(async () => {
      deleteBtn?.click();
      await Promise.resolve();
      await Promise.resolve();
    });
    await flushAsync();

    expect(api.teamVaultDeleteSecret).toHaveBeenCalledWith("TEAM_API_KEY");
    expect(container.textContent).not.toContain("TEAM_API_KEY");

    api.teamVaultLock.mockResolvedValueOnce(vaultStatus({ exists: true, unlocked: false }));
    await act(async () => {
      findButton(container, "Lock", true).click();
      await Promise.resolve();
      await Promise.resolve();
    });
    await flushAsync();

    expect(container.querySelector('[data-testid="team-vault-lock-state"]')?.textContent).toBe(
      "Locked",
    );
    expect(container.querySelector('[aria-label="New team secret name"]')).toBeNull();
  });

  it("reports wrong passphrase and missing-workspace errors, then unlocks successfully", async () => {
    api.teamVaultStatus.mockResolvedValue(
      vaultStatus({ exists: true, unlocked: false, secretNames: [] }),
    );
    const container = mountDrawer();
    await flushAsync();

    act(() => {
      findButton(container, "Team Vault", true).click();
    });

    const passInput = queryInput(container, "Team vault passphrase");
    act(() => {
      setInputValue(passInput, "wrong-pass");
    });
    api.teamVaultUnlock.mockRejectedValueOnce(
      new Error("invalid passphrase or corrupted vault"),
    );
    await act(async () => {
      findButton(container, "Unlock", true).click();
      await Promise.resolve();
      await Promise.resolve();
    });
    await flushAsync();

    expect(api.teamVaultUnlock).toHaveBeenLastCalledWith("wrong-pass");
    expect(container.querySelector('[data-testid="team-vault-error"]')?.textContent).toContain(
      "invalid passphrase or corrupted vault",
    );
    expect(passInput.value).toBe("");
    expect(container.textContent).not.toContain("wrong-pass");
    expect(container.querySelector('[data-testid="team-vault-lock-state"]')?.textContent).toBe(
      "Locked",
    );
    expect(container.querySelector('[aria-label="New team secret name"]')).toBeNull();

    act(() => {
      setInputValue(passInput, "right-pass");
    });
    api.teamVaultUnlock.mockResolvedValueOnce(
      vaultStatus({
        exists: true,
        unlocked: true,
        secretNames: ["TEAM_KEY"],
      }),
    );
    api.teamVaultList.mockResolvedValueOnce([secretEntry("TEAM_KEY", "••••••••7777")]);
    await act(async () => {
      findButton(container, "Unlock", true).click();
      await Promise.resolve();
      await Promise.resolve();
    });
    await flushAsync();

    expect(api.teamVaultUnlock).toHaveBeenLastCalledWith("right-pass");
    expect(container.querySelector('[data-testid="team-vault-error"]')).toBeNull();
    expect(container.querySelector('[data-testid="team-vault-lock-state"]')?.textContent).toBe(
      "Unlocked",
    );
    expect(container.textContent).toContain("TEAM_KEY");
    expect(container.textContent).toContain("••••••••7777");
    expect(container.textContent).not.toContain("right-pass");

    act(() => {
      setInputValue(passInput, "pass-no-ws");
    });
    api.teamVaultCreate.mockRejectedValueOnce(new Error("no workspace is open"));
    await act(async () => {
      findButton(container, "Create", true).click();
      await Promise.resolve();
      await Promise.resolve();
    });
    await flushAsync();

    expect(api.teamVaultCreate).toHaveBeenLastCalledWith("pass-no-ws");
    expect(container.querySelector('[data-testid="team-vault-error"]')?.textContent).toContain(
      "no workspace is open",
    );
    expect(passInput.value).toBe("");
    expect(container.textContent).not.toContain("pass-no-ws");
  });
});

describe("EnvironmentVaultDrawer — team share", () => {
  it("exports and imports bundles with flags, busy state, messages, and errors", async () => {
    const container = mountDrawer();
    await flushAsync();

    act(() => {
      findButton(container, "Team Share", true).click();
    });

    const exportInput = queryInput(container, "Bundle export path");
    const includeExportVault = queryInput(container, "Include team vault in export");
    act(() => {
      setInputValue(exportInput, "/tmp/team-bundle.radome.json");
      includeExportVault.click();
    });
    expect(includeExportVault.checked).toBe(true);

    let resolveExport: (summary: TeamBundleSummary) => void = () => {};
    api.exportTeamBundle.mockImplementationOnce(
      () =>
        new Promise<TeamBundleSummary>((resolve) => {
          resolveExport = resolve;
        }),
    );
    act(() => {
      findButton(container, "Export bundle", true).click();
    });
    expect(api.exportTeamBundle).toHaveBeenCalledWith({
      outputPath: "/tmp/team-bundle.radome.json",
      includeVault: true,
    });
    expect(findButton(container, "Export bundle", true).disabled).toBe(true);
    expect(container.querySelector('[aria-busy="true"]')).not.toBeNull();

    await act(async () => {
      resolveExport(
        bundleSummary({
          path: "/tmp/team-bundle.radome.json",
          includedVault: true,
        }),
      );
      await Promise.resolve();
      await Promise.resolve();
    });
    await flushAsync();

    expect(container.querySelector('[aria-busy="true"]')).toBeNull();
    expect(container.querySelector('[data-testid="bundle-message"]')?.textContent).toBe(
      "Exported 6 files (vault: included) -> /tmp/team-bundle.radome.json (1234 bytes)",
    );

    api.exportTeamBundle.mockRejectedValueOnce(
      new Error("mock: failed to write team bundle"),
    );
    await act(async () => {
      findButton(container, "Export bundle", true).click();
      await Promise.resolve();
      await Promise.resolve();
    });
    await flushAsync();

    expect(container.querySelector('[data-testid="bundle-error"]')?.textContent).toContain(
      "mock: failed to write team bundle",
    );
    expect(container.querySelector('[data-testid="bundle-message"]')).toBeNull();

    const importInput = queryInput(container, "Bundle import path");
    const includeImportVault = queryInput(container, "Include team vault from bundle");
    const overwriteVault = queryInput(container, "Overwrite existing team vault");
    act(() => {
      setInputValue(importInput, "/tmp/import-bundle.radome.json");
      includeImportVault.click();
      overwriteVault.click();
    });
    expect(includeImportVault.checked).toBe(true);
    expect(overwriteVault.checked).toBe(true);

    api.importTeamBundle.mockResolvedValueOnce(
      bundleSummary({
        path: "/tmp/import-bundle.radome.json",
        includedVault: true,
        vaultSkippedExisting: true,
      }),
    );
    await act(async () => {
      findButton(container, "Import bundle", true).click();
      await Promise.resolve();
      await Promise.resolve();
    });
    await flushAsync();

    expect(api.importTeamBundle).toHaveBeenCalledWith({
      inputPath: "/tmp/import-bundle.radome.json",
      includeVault: true,
      overwriteVault: true,
    });
    expect(container.querySelector('[data-testid="bundle-error"]')).toBeNull();
    expect(container.querySelector('[data-testid="bundle-message"]')?.textContent).toBe(
      "Imported 6 files -> /tmp/import-bundle.radome.json (1234 bytes); vault skipped (already exists)",
    );

    api.importTeamBundle.mockRejectedValueOnce(new Error("mock: team bundle not found"));
    await act(async () => {
      findButton(container, "Import bundle", true).click();
      await Promise.resolve();
      await Promise.resolve();
    });
    await flushAsync();

    expect(container.querySelector('[data-testid="bundle-error"]')?.textContent).toContain(
      "mock: team bundle not found",
    );
    expect(container.querySelector('[data-testid="bundle-message"]')).toBeNull();
  });
});

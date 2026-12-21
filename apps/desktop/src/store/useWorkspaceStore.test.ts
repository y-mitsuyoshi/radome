import { beforeEach, describe, expect, it, vi } from "vitest";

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

import { useWorkspaceStore } from "./useWorkspaceStore";
import type {
  EnvironmentDto,
  TeamBundleSummary,
  TeamVaultStatus,
  VaultSecretEntry,
  WorkspaceEnvironmentsDto,
} from "../lib/types";

function envDto(name: string, variables: Record<string, string>): EnvironmentDto {
  return { name, fileName: `${name}.yaml`, variables };
}

function sampleEnvs(): EnvironmentDto[] {
  return [
    envDto("base", { BASE_URL: "https://base.example", API_VERSION: "v1" }),
    envDto("dev", { BASE_URL: "http://dev.example" }),
    envDto("prod", { BASE_URL: "https://prod.example" }),
  ];
}

function envsDto(activeEnv = "dev", environments = sampleEnvs()): WorkspaceEnvironmentsDto {
  return { activeEnv, environments };
}

function vaultStatus(overrides: Partial<TeamVaultStatus> = {}): TeamVaultStatus {
  return {
    exists: true,
    unlocked: false,
    path: ".radome/secrets.vault.enc",
    secretNames: [],
    ...overrides,
  };
}

function secretEntry(name: string, preview = "••••••••1234"): VaultSecretEntry {
  return { name, maskedPreview: preview, updatedAt: "" };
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

function defaultEnvVariables() {
  return [
    { id: "ev-1", key: "BASE_URL", value: "https://api.example.invalid", layer: "base", enabled: true },
    { id: "ev-2", key: "BASE_URL", value: "http://mock.invalid", layer: "dev", enabled: true },
    { id: "ev-3", key: "BASE_URL", value: "https://staging.example.invalid", layer: "staging", enabled: true },
    { id: "ev-4", key: "BASE_URL", value: "https://prod.example.invalid", layer: "prod", enabled: true },
    { id: "ev-5", key: "API_VERSION", value: "v1", layer: "base", enabled: true },
  ];
}

beforeEach(() => {
  for (const fn of Object.values(api)) {
    fn.mockReset();
  }
  api.loadWorkspaceEnvironments.mockResolvedValue(envsDto());
  api.teamVaultStatus.mockResolvedValue(vaultStatus({ exists: true, unlocked: false }));
  api.teamVaultList.mockResolvedValue([]);
  api.listWorkspaceTree.mockResolvedValue([]);
  api.openRadomeWorkspace.mockResolvedValue({
    schema_version: 1,
    id: "ws_local_default",
    name: "radome-workspace",
    ai_policy: "local_only",
    path: "./workspace",
  });
  useWorkspaceStore.setState({
    workspace: {
      schema_version: 1,
      id: "ws_local_default",
      name: "radome-workspace",
      ai_policy: "local_only",
      path: "./workspace",
    },
    tree: [],
    sidebarFilter: "",
    activeEnv: "dev",
    environments: [],
    envVariables: defaultEnvVariables(),
    envDirty: false,
    envBusy: false,
    envError: null,
    vaultSecrets: [],
    revealedSecrets: {},
    vaultError: null,
    teamVault: { exists: false, unlocked: false, path: null, secretNames: [] },
    teamVaultSecrets: [],
    teamVaultError: null,
    bundleBusy: false,
    bundleMessage: null,
    bundleError: null,
  });
});

describe("environment loading and persistence", () => {
  it("loadInitialWorkspace loads tree, local secrets, environments and team vault status in parallel", async () => {
    api.listWorkspaceTree.mockResolvedValue([]);
    api.listVaultSecrets.mockResolvedValue([secretEntry("API_TOKEN")]);
    api.loadWorkspaceEnvironments.mockResolvedValue(envsDto("prod"));
    api.teamVaultStatus.mockResolvedValue(vaultStatus({ exists: true, unlocked: false }));

    await useWorkspaceStore.getState().loadInitialWorkspace();

    const state = useWorkspaceStore.getState();
    expect(state.tree).toEqual([]);
    expect(state.vaultSecrets).toEqual([secretEntry("API_TOKEN")]);
    expect(state.environments).toEqual(sampleEnvs());
    expect(state.activeEnv).toBe("prod");
    expect(state.envDirty).toBe(false);
    expect(state.envError).toBeNull();
    expect(state.envVariables).toEqual([
      { id: "env-base-0", key: "BASE_URL", value: "https://base.example", layer: "base", enabled: true },
      { id: "env-base-1", key: "API_VERSION", value: "v1", layer: "base", enabled: true },
      { id: "env-dev-0", key: "BASE_URL", value: "http://dev.example", layer: "dev", enabled: true },
      { id: "env-prod-0", key: "BASE_URL", value: "https://prod.example", layer: "prod", enabled: true },
    ]);
    expect(state.teamVault).toEqual(vaultStatus({ exists: true, unlocked: false }));
    expect(state.teamVaultSecrets).toEqual([]);
    expect(state.teamVaultError).toBeNull();
    expect(api.teamVaultList).not.toHaveBeenCalled();
  });

  it("loadInitialWorkspace keeps graceful defaults when env/team commands fail", async () => {
    api.listWorkspaceTree.mockResolvedValue([]);
    api.listVaultSecrets.mockResolvedValue([]);
    api.loadWorkspaceEnvironments.mockRejectedValue(new Error("unknown command"));
    api.teamVaultStatus.mockRejectedValue(new Error("team vault command missing"));

    await useWorkspaceStore.getState().loadInitialWorkspace();

    const state = useWorkspaceStore.getState();
    expect(state.environments).toEqual([]);
    expect(state.activeEnv).toBe("dev");
    expect(state.envVariables).toEqual(defaultEnvVariables());
    expect(state.envError).toBe("unknown command");
    expect(state.teamVaultError).toBe("team vault command missing");
    expect(state.teamVault).toEqual({ exists: false, unlocked: false, path: null, secretNames: [] });
  });

  it("loadInitialWorkspace lists team vault secrets when the vault is already unlocked", async () => {
    api.listWorkspaceTree.mockResolvedValue([]);
    api.listVaultSecrets.mockResolvedValue([]);
    api.loadWorkspaceEnvironments.mockResolvedValue(envsDto());
    api.teamVaultStatus.mockResolvedValue(
      vaultStatus({ exists: true, unlocked: true, secretNames: ["TEAM_KEY"] }),
    );
    api.teamVaultList.mockResolvedValue([secretEntry("TEAM_KEY")]);

    await useWorkspaceStore.getState().loadInitialWorkspace();

    const state = useWorkspaceStore.getState();
    expect(state.teamVault.unlocked).toBe(true);
    expect(state.teamVaultSecrets).toEqual([secretEntry("TEAM_KEY")]);
    expect(state.teamVaultError).toBeNull();
  });

  it("loadEnvironments hydrates rows and clears dirty state, keeping rows on failure", async () => {
    useWorkspaceStore.setState({ envDirty: true, activeEnv: "staging" });
    api.loadWorkspaceEnvironments.mockResolvedValue(envsDto("prod"));

    await useWorkspaceStore.getState().loadEnvironments();

    let state = useWorkspaceStore.getState();
    expect(state.activeEnv).toBe("prod");
    expect(state.environments).toEqual(sampleEnvs());
    expect(state.envDirty).toBe(false);
    expect(state.envBusy).toBe(false);
    expect(state.envError).toBeNull();
    expect(state.envVariables.filter((v) => v.layer === "dev")).toEqual([
      { id: "env-dev-0", key: "BASE_URL", value: "http://dev.example", layer: "dev", enabled: true },
    ]);

    const before = useWorkspaceStore.getState().environments;
    api.loadWorkspaceEnvironments.mockRejectedValueOnce(new Error("no workspace is open"));
    await useWorkspaceStore.getState().loadEnvironments();
    state = useWorkspaceStore.getState();
    expect(state.envError).toBe("no workspace is open");
    expect(state.envBusy).toBe(false);
    expect(state.environments).toEqual(before);
  });

  it("saveEnvLayer sends enabled rows with later duplicate keys winning and clears envDirty", async () => {
    const devDto = envDto("dev", { BASE_URL: "https://two.example", EMPTY: "" });
    api.saveWorkspaceEnvironment.mockResolvedValue(devDto);
    useWorkspaceStore.setState({
      envDirty: true,
      envVariables: [
        { id: "a", key: " BASE_URL ", value: "https://one.example", layer: "dev", enabled: true },
        { id: "b", key: "BASE_URL", value: "https://two.example", layer: "dev", enabled: true },
        { id: "c", key: "DISABLED", value: "no", layer: "dev", enabled: false },
        { id: "d", key: "EMPTY", value: "", layer: "dev", enabled: true },
        { id: "e", key: "   ", value: "skip", layer: "dev", enabled: true },
        { id: "f", key: "BASE_URL", value: "https://base.example", layer: "base", enabled: true },
      ],
    });

    await useWorkspaceStore.getState().saveEnvLayer("dev");

    expect(api.saveWorkspaceEnvironment).toHaveBeenCalledWith("dev", {
      BASE_URL: "https://two.example",
      EMPTY: "",
    });
    const state = useWorkspaceStore.getState();
    expect(state.envDirty).toBe(false);
    expect(state.envBusy).toBe(false);
    expect(state.envError).toBeNull();
    expect(state.environments).toEqual([devDto]);
    expect(state.envVariables.filter((v) => v.layer === "base")).toEqual([
      { id: "f", key: "BASE_URL", value: "https://base.example", layer: "base", enabled: true },
    ]);
    expect(state.envVariables.filter((v) => v.layer === "dev")).toEqual([
      { id: "env-dev-0", key: "BASE_URL", value: "https://two.example", layer: "dev", enabled: true },
      { id: "env-dev-1", key: "EMPTY", value: "", layer: "dev", enabled: true },
    ]);
  });

  it("saveEnvLayer replaces an existing environment entry and reports errors without clearing dirty", async () => {
    const existing = envDto("dev", { OLD: "1" });
    useWorkspaceStore.setState({ environments: [envDto("base", {}), existing], envDirty: true });
    const saved = envDto("dev", { NEW: "2" });
    api.saveWorkspaceEnvironment.mockResolvedValue(saved);

    await useWorkspaceStore.getState().saveEnvLayer("dev");
    expect(useWorkspaceStore.getState().environments).toEqual([envDto("base", {}), saved]);

    useWorkspaceStore.setState({ envDirty: true });
    api.saveWorkspaceEnvironment.mockRejectedValueOnce(new Error("invalid environment name"));
    await useWorkspaceStore.getState().saveEnvLayer("dev");
    const state = useWorkspaceStore.getState();
    expect(state.envDirty).toBe(true);
    expect(state.envError).toBe("invalid environment name");
    expect(state.envBusy).toBe(false);
  });

  it("setActiveEnv persists optimistically and rolls back on failure", async () => {
    let resolveActive: (dto: WorkspaceEnvironmentsDto) => void = () => {};
    api.setActiveEnvironment.mockImplementationOnce(
      () =>
        new Promise<WorkspaceEnvironmentsDto>((resolve) => {
          resolveActive = resolve;
        }),
    );

    const pending = useWorkspaceStore.getState().setActiveEnv("prod");
    expect(useWorkspaceStore.getState().activeEnv).toBe("prod");
    expect(api.setActiveEnvironment).toHaveBeenCalledWith("prod");
    resolveActive(envsDto("prod"));
    await pending;

    let state = useWorkspaceStore.getState();
    expect(state.activeEnv).toBe("prod");
    expect(state.environments).toEqual(sampleEnvs());
    expect(state.envError).toBeNull();
    expect(state.envVariables.filter((v) => v.layer === "dev")).toHaveLength(1);

    api.setActiveEnvironment.mockRejectedValueOnce(new Error("no workspace is open"));
    await useWorkspaceStore.getState().setActiveEnv("staging");
    state = useWorkspaceStore.getState();
    expect(state.activeEnv).toBe("prod");
    expect(state.envError).toBe("no workspace is open");
  });

  it("setActiveEnv preserves unsaved local env rows while envDirty is true", async () => {
    const localRows = [
      { id: "local-1", key: "BASE_URL", value: "http://edited.example", layer: "dev", enabled: true },
    ];
    useWorkspaceStore.setState({ envDirty: true, envVariables: localRows });
    api.setActiveEnvironment.mockResolvedValue(envsDto("prod"));

    await useWorkspaceStore.getState().setActiveEnv("prod");

    const state = useWorkspaceStore.getState();
    expect(state.activeEnv).toBe("prod");
    expect(state.envVariables).toEqual(localRows);
    expect(state.environments).toEqual(sampleEnvs());
  });

  it("addEnvironment saves an empty environment and guards blank/duplicate names", async () => {
    api.saveWorkspaceEnvironment.mockResolvedValue(envDto("qa", {}));

    await useWorkspaceStore.getState().addEnvironment(" qa ");
    expect(api.saveWorkspaceEnvironment).toHaveBeenCalledWith("qa", {});
    expect(useWorkspaceStore.getState().environments).toEqual([envDto("qa", {})]);
    expect(useWorkspaceStore.getState().envBusy).toBe(false);
    expect(useWorkspaceStore.getState().envError).toBeNull();

    await useWorkspaceStore.getState().addEnvironment("qa");
    expect(api.saveWorkspaceEnvironment).toHaveBeenCalledTimes(1);
    expect(useWorkspaceStore.getState().envError).toBe('Environment "qa" already exists.');

    await useWorkspaceStore.getState().addEnvironment("   ");
    expect(api.saveWorkspaceEnvironment).toHaveBeenCalledTimes(1);
    expect(useWorkspaceStore.getState().envError).toBe("Environment name is required.");
  });

  it("addEnvironment records backend validation errors", async () => {
    api.saveWorkspaceEnvironment.mockRejectedValueOnce(
      new Error('Invalid environment name "../x": use 1-32 characters from [A-Za-z0-9_-].'),
    );
    await useWorkspaceStore.getState().addEnvironment("../x");
    const state = useWorkspaceStore.getState();
    expect(state.envError).toContain("Invalid environment name");
    expect(state.envBusy).toBe(false);
    expect(state.environments).toEqual([]);
  });

  it("marks envDirty on add/update/remove variable edits", () => {
    useWorkspaceStore.setState({ envDirty: false });
    useWorkspaceStore.getState().addEnvVariable("dev");
    let state = useWorkspaceStore.getState();
    expect(state.envDirty).toBe(true);
    const added = state.envVariables[state.envVariables.length - 1];
    expect(added).toMatchObject({ key: "", value: "", layer: "dev", enabled: true });

    useWorkspaceStore.setState({ envDirty: false });
    useWorkspaceStore.getState().updateEnvVariable(added?.id ?? "", { key: "NEW_KEY", value: "v" });
    state = useWorkspaceStore.getState();
    expect(state.envDirty).toBe(true);
    expect(state.envVariables.find((v) => v.id === added?.id)).toMatchObject({
      key: "NEW_KEY",
      value: "v",
    });

    useWorkspaceStore.setState({ envDirty: false });
    useWorkspaceStore.getState().removeEnvVariable(added?.id ?? "");
    state = useWorkspaceStore.getState();
    expect(state.envDirty).toBe(true);
    expect(state.envVariables.some((v) => v.id === added?.id)).toBe(false);
  });

  it("openWorkspace refreshes environments and team vault status after loading", async () => {
    api.openRadomeWorkspace.mockResolvedValue({
      schema_version: 1,
      id: "ws_opened",
      name: "opened",
      ai_policy: "local_only",
      path: "/tmp/ws",
    });
    api.listWorkspaceTree.mockResolvedValue([]);
    api.loadWorkspaceEnvironments.mockResolvedValue(envsDto("prod"));
    api.teamVaultStatus.mockResolvedValue(vaultStatus({ exists: true, unlocked: false }));

    await useWorkspaceStore.getState().openWorkspace("/tmp/ws");

    const state = useWorkspaceStore.getState();
    expect(state.workspace.id).toBe("ws_opened");
    expect(state.workspace.path).toBe("/tmp/ws");
    expect(state.environments).toEqual(sampleEnvs());
    expect(state.activeEnv).toBe("prod");
    expect(state.teamVault.exists).toBe(true);
    expect(api.loadWorkspaceEnvironments).toHaveBeenCalledTimes(1);
    expect(api.teamVaultStatus).toHaveBeenCalledTimes(1);
  });
});

describe("team vault actions", () => {
  it("refreshTeamVault stores status and only lists secrets when unlocked", async () => {
    api.teamVaultStatus.mockResolvedValueOnce(
      vaultStatus({ exists: true, unlocked: false, secretNames: ["TEAM_KEY"] }),
    );
    await useWorkspaceStore.getState().refreshTeamVault();
    expect(useWorkspaceStore.getState().teamVault.unlocked).toBe(false);
    expect(useWorkspaceStore.getState().teamVaultSecrets).toEqual([]);
    expect(api.teamVaultList).not.toHaveBeenCalled();

    api.teamVaultStatus.mockResolvedValueOnce(
      vaultStatus({ exists: true, unlocked: true, secretNames: ["TEAM_KEY"] }),
    );
    api.teamVaultList.mockResolvedValueOnce([secretEntry("TEAM_KEY")]);
    await useWorkspaceStore.getState().refreshTeamVault();
    expect(useWorkspaceStore.getState().teamVaultSecrets).toEqual([secretEntry("TEAM_KEY")]);
    expect(useWorkspaceStore.getState().teamVaultError).toBeNull();

    api.teamVaultStatus.mockRejectedValueOnce(new Error("no workspace is open"));
    await useWorkspaceStore.getState().refreshTeamVault();
    expect(useWorkspaceStore.getState().teamVaultError).toBe("no workspace is open");
    expect(useWorkspaceStore.getState().teamVault.unlocked).toBe(true);
  });

  it("createTeamVault creates, unlocks and loads the (empty) secret list", async () => {
    const created = vaultStatus({ exists: true, unlocked: true });
    api.teamVaultCreate.mockResolvedValue(created);
    api.teamVaultList.mockResolvedValue([]);

    await useWorkspaceStore.getState().createTeamVault("correct horse battery staple");

    expect(api.teamVaultCreate).toHaveBeenCalledWith("correct horse battery staple");
    expect(api.teamVaultList).toHaveBeenCalledTimes(1);
    let state = useWorkspaceStore.getState();
    expect(state.teamVault).toEqual(created);
    expect(state.teamVaultSecrets).toEqual([]);
    expect(state.teamVaultError).toBeNull();

    api.teamVaultCreate.mockRejectedValueOnce(new Error("team vault already exists"));
    await useWorkspaceStore.getState().createTeamVault("another passphrase");
    state = useWorkspaceStore.getState();
    expect(state.teamVaultError).toBe("team vault already exists");
    expect(state.teamVault.exists).toBe(true);
  });

  it("unlockTeamVault reports wrong passphrases and loads secrets on success", async () => {
    useWorkspaceStore.setState({ teamVault: vaultStatus({ exists: true, unlocked: false }) });

    api.teamVaultUnlock.mockRejectedValueOnce(new Error("invalid passphrase or corrupted vault"));
    await useWorkspaceStore.getState().unlockTeamVault("wrong");
    let state = useWorkspaceStore.getState();
    expect(state.teamVaultError).toBe("invalid passphrase or corrupted vault");
    expect(state.teamVault.unlocked).toBe(false);
    expect(state.teamVaultSecrets).toEqual([]);
    expect(api.teamVaultList).not.toHaveBeenCalled();

    api.teamVaultUnlock.mockResolvedValueOnce(
      vaultStatus({ exists: true, unlocked: true, secretNames: ["TEAM_KEY"] }),
    );
    api.teamVaultList.mockResolvedValueOnce([secretEntry("TEAM_KEY")]);
    await useWorkspaceStore.getState().unlockTeamVault("right");
    state = useWorkspaceStore.getState();
    expect(state.teamVault.unlocked).toBe(true);
    expect(state.teamVaultSecrets).toEqual([secretEntry("TEAM_KEY")]);
    expect(state.teamVaultError).toBeNull();
  });

  it("lockTeamVault clears decrypted secret entries and surfaces errors", async () => {
    useWorkspaceStore.setState({
      teamVault: vaultStatus({ exists: true, unlocked: true, secretNames: ["TEAM_KEY"] }),
      teamVaultSecrets: [secretEntry("TEAM_KEY")],
    });
    const locked = vaultStatus({ exists: true, unlocked: false });
    api.teamVaultLock.mockResolvedValue(locked);

    await useWorkspaceStore.getState().lockTeamVault();
    let state = useWorkspaceStore.getState();
    expect(api.teamVaultLock).toHaveBeenCalledTimes(1);
    expect(state.teamVault).toEqual(locked);
    expect(state.teamVaultSecrets).toEqual([]);
    expect(state.teamVaultError).toBeNull();

    api.teamVaultLock.mockRejectedValueOnce(new Error("team vault lock failed"));
    await useWorkspaceStore.getState().lockTeamVault();
    state = useWorkspaceStore.getState();
    expect(state.teamVaultError).toBe("team vault lock failed");
  });

  it("saveTeamVaultSecret upserts sorted entries and keeps teamVault metadata in sync", async () => {
    useWorkspaceStore.setState({
      teamVault: vaultStatus({ exists: true, unlocked: true, secretNames: ["ALPHA"] }),
      teamVaultSecrets: [secretEntry("ALPHA", "••••••••0000")],
    });
    api.teamVaultSetSecret.mockResolvedValueOnce(secretEntry("BETA", "••••••••9999"));

    await useWorkspaceStore.getState().saveTeamVaultSecret("BETA", "secret-value-9999");

    expect(api.teamVaultSetSecret).toHaveBeenCalledWith("BETA", "secret-value-9999");
    let state = useWorkspaceStore.getState();
    expect(state.teamVaultSecrets).toEqual([
      secretEntry("ALPHA", "••••••••0000"),
      secretEntry("BETA", "••••••••9999"),
    ]);
    expect(state.teamVault.secretNames).toEqual(["ALPHA", "BETA"]);
    expect(state.teamVault.unlocked).toBe(true);
    expect(state.teamVault.exists).toBe(true);
    expect(state.teamVaultError).toBeNull();

    // Updating an existing secret replaces the entry instead of duplicating it.
    api.teamVaultSetSecret.mockResolvedValueOnce(secretEntry("ALPHA", "••••••••7777"));
    await useWorkspaceStore.getState().saveTeamVaultSecret("ALPHA", "secret-value-7777");
    state = useWorkspaceStore.getState();
    expect(state.teamVaultSecrets).toEqual([
      secretEntry("ALPHA", "••••••••7777"),
      secretEntry("BETA", "••••••••9999"),
    ]);

    api.teamVaultSetSecret.mockRejectedValueOnce(new Error("team vault is locked"));
    await useWorkspaceStore.getState().saveTeamVaultSecret("GAMMA", "x");
    state = useWorkspaceStore.getState();
    expect(state.teamVaultError).toBe("team vault is locked");
    expect(state.teamVaultSecrets.map((s) => s.name)).toEqual(["ALPHA", "BETA"]);
  });

  it("removeTeamVaultSecret removes the entry and updates secret names", async () => {
    useWorkspaceStore.setState({
      teamVault: vaultStatus({ exists: true, unlocked: true, secretNames: ["ALPHA", "BETA"] }),
      teamVaultSecrets: [secretEntry("ALPHA"), secretEntry("BETA")],
    });
    api.teamVaultDeleteSecret.mockResolvedValue(undefined);

    await useWorkspaceStore.getState().removeTeamVaultSecret("ALPHA");

    expect(api.teamVaultDeleteSecret).toHaveBeenCalledWith("ALPHA");
    let state = useWorkspaceStore.getState();
    expect(state.teamVaultSecrets).toEqual([secretEntry("BETA")]);
    expect(state.teamVault.secretNames).toEqual(["BETA"]);
    expect(state.teamVaultError).toBeNull();

    api.teamVaultDeleteSecret.mockRejectedValueOnce(new Error("team vault is locked"));
    await useWorkspaceStore.getState().removeTeamVaultSecret("BETA");
    state = useWorkspaceStore.getState();
    expect(state.teamVaultError).toBe("team vault is locked");
    expect(state.teamVaultSecrets).toEqual([secretEntry("BETA")]);
  });
});

describe("team bundle actions", () => {
  it("exportBundle tracks busy state and formats the success message", async () => {
    let resolveExport: (summary: TeamBundleSummary) => void = () => {};
    api.exportTeamBundle.mockImplementationOnce(
      () =>
        new Promise<TeamBundleSummary>((resolve) => {
          resolveExport = resolve;
        }),
    );

    const pending = useWorkspaceStore
      .getState()
      .exportBundle("/tmp/team.radome.json", true);
    expect(useWorkspaceStore.getState().bundleBusy).toBe(true);
    expect(useWorkspaceStore.getState().bundleError).toBeNull();
    expect(useWorkspaceStore.getState().bundleMessage).toBeNull();

    resolveExport(
      bundleSummary({
        path: "/tmp/team.radome.json",
        fileCount: 6,
        includedVault: true,
        bytes: 1234,
      }),
    );
    await pending;

    expect(api.exportTeamBundle).toHaveBeenCalledWith({
      outputPath: "/tmp/team.radome.json",
      includeVault: true,
    });
    let state = useWorkspaceStore.getState();
    expect(state.bundleBusy).toBe(false);
    expect(state.bundleError).toBeNull();
    expect(state.bundleMessage).toBe(
      "Exported 6 files (vault: included) -> /tmp/team.radome.json (1234 bytes)",
    );

    api.exportTeamBundle.mockResolvedValueOnce(
      bundleSummary({ path: "/tmp/no-vault.json", fileCount: 4, includedVault: false, bytes: 800 }),
    );
    await useWorkspaceStore.getState().exportBundle("/tmp/no-vault.json", false);
    state = useWorkspaceStore.getState();
    expect(state.bundleMessage).toBe(
      "Exported 4 files (vault: excluded) -> /tmp/no-vault.json (800 bytes)",
    );
  });

  it("exportBundle stores errors without throwing", async () => {
    api.exportTeamBundle.mockRejectedValueOnce(
      new Error("cannot include team vault: team vault does not exist"),
    );
    await expect(
      useWorkspaceStore.getState().exportBundle("/tmp/team.radome.json", true),
    ).resolves.toBeUndefined();
    const state = useWorkspaceStore.getState();
    expect(state.bundleBusy).toBe(false);
    expect(state.bundleMessage).toBeNull();
    expect(state.bundleError).toBe("cannot include team vault: team vault does not exist");
  });

  it("importBundle reports plain imports and skips the vault when it already exists", async () => {
    const teamVault = vaultStatus({ exists: true, unlocked: true, secretNames: ["OLD"] });
    useWorkspaceStore.setState({ teamVault, teamVaultSecrets: [secretEntry("OLD")] });
    api.teamVaultStatus.mockResolvedValue(teamVault);
    api.teamVaultList.mockResolvedValue([secretEntry("OLD")]);
    api.importTeamBundle.mockResolvedValueOnce(
      bundleSummary({
        path: "/tmp/in.json",
        fileCount: 4,
        includedVault: false,
        vaultImported: false,
        vaultSkippedExisting: false,
        bytes: 900,
      }),
    );

    await useWorkspaceStore.getState().importBundle("/tmp/in.json", false, false);

    expect(api.importTeamBundle).toHaveBeenCalledWith({
      inputPath: "/tmp/in.json",
      includeVault: false,
      overwriteVault: false,
    });
    let state = useWorkspaceStore.getState();
    expect(state.bundleBusy).toBe(false);
    expect(state.bundleError).toBeNull();
    expect(state.bundleMessage).toBe(
      "Imported 4 files -> /tmp/in.json (900 bytes); vault not imported",
    );
    expect(state.teamVault).toEqual(teamVault);
    expect(state.teamVaultSecrets).toEqual([secretEntry("OLD")]);

    api.importTeamBundle.mockResolvedValueOnce(
      bundleSummary({
        path: "/tmp/in-with-vault.json",
        fileCount: 5,
        includedVault: true,
        vaultImported: false,
        vaultSkippedExisting: true,
        bytes: 990,
      }),
    );
    await useWorkspaceStore.getState().importBundle("/tmp/in-with-vault.json", true, false);
    state = useWorkspaceStore.getState();
    expect(state.bundleMessage).toBe(
      "Imported 5 files -> /tmp/in-with-vault.json (990 bytes); vault skipped (already exists)",
    );
    // Skipped vault leaves the existing unlocked state untouched.
    expect(state.teamVault).toEqual(teamVault);
  });

  it("importBundle locks and resets team vault state when a vault was imported", async () => {
    useWorkspaceStore.setState({
      teamVault: vaultStatus({ exists: true, unlocked: true, secretNames: ["OLD"] }),
      teamVaultSecrets: [secretEntry("OLD")],
      teamVaultError: "stale error",
    });
    api.importTeamBundle.mockResolvedValueOnce(
      bundleSummary({
        path: "/tmp/with-vault.json",
        fileCount: 7,
        includedVault: true,
        vaultImported: true,
        vaultSkippedExisting: false,
        bytes: 2048,
      }),
    );

    await useWorkspaceStore.getState().importBundle("/tmp/with-vault.json", true, true);

    expect(api.importTeamBundle).toHaveBeenCalledWith({
      inputPath: "/tmp/with-vault.json",
      includeVault: true,
      overwriteVault: true,
    });
    const state = useWorkspaceStore.getState();
    expect(state.bundleBusy).toBe(false);
    expect(state.bundleError).toBeNull();
    expect(state.bundleMessage).toBe(
      "Imported 7 files -> /tmp/with-vault.json (2048 bytes); vault imported",
    );
    expect(state.teamVault).toEqual({
      exists: true,
      unlocked: false,
      path: ".radome/secrets.vault.enc",
      secretNames: [],
    });
    expect(state.teamVaultSecrets).toEqual([]);
  });

  it("importBundle refreshes tree, environments, workspace config and team vault after import", async () => {
    useWorkspaceStore.setState({
      workspace: {
        schema_version: 1,
        id: "ws_old",
        name: "old-workspace",
        ai_policy: "local_only",
        path: "/tmp/imported-ws",
      },
      tree: [],
    });
    const importedTree = [
      {
        id: "fld-imported",
        kind: "folder" as const,
        name: "Imported",
        children: [],
      },
    ];
    api.importTeamBundle.mockResolvedValueOnce(
      bundleSummary({
        path: "/tmp/imported.json",
        fileCount: 9,
        includedVault: true,
        vaultImported: true,
        bytes: 4096,
      }),
    );
    api.listWorkspaceTree.mockResolvedValueOnce(importedTree);
    api.loadWorkspaceEnvironments.mockResolvedValueOnce(
      envsDto("prod", [envDto("prod", { BASE_URL: "https://imported.example" })]),
    );
    api.openRadomeWorkspace.mockResolvedValueOnce({
      schema_version: 1,
      id: "ws_imported",
      name: "imported-workspace",
      ai_policy: "cloud_allowed",
      path: "/tmp/imported-ws",
    });
    api.teamVaultStatus.mockResolvedValueOnce(
      vaultStatus({ exists: true, unlocked: true, secretNames: ["TEAM_KEY"] }),
    );
    api.teamVaultList.mockResolvedValueOnce([secretEntry("TEAM_KEY", "••••••••4321")]);

    await useWorkspaceStore.getState().importBundle("/tmp/imported.json", true, true);

    expect(api.importTeamBundle).toHaveBeenCalledWith({
      inputPath: "/tmp/imported.json",
      includeVault: true,
      overwriteVault: true,
    });
    expect(api.listWorkspaceTree).toHaveBeenCalledTimes(1);
    expect(api.openRadomeWorkspace).toHaveBeenCalledWith("/tmp/imported-ws");
    expect(api.loadWorkspaceEnvironments).toHaveBeenCalledTimes(1);
    expect(api.teamVaultStatus).toHaveBeenCalledTimes(1);
    const state = useWorkspaceStore.getState();
    expect(state.bundleBusy).toBe(false);
    expect(state.bundleError).toBeNull();
    expect(state.bundleMessage).toBe(
      "Imported 9 files -> /tmp/imported.json (4096 bytes); vault imported",
    );
    expect(state.tree).toEqual(importedTree);
    expect(state.environments).toEqual([
      envDto("prod", { BASE_URL: "https://imported.example" }),
    ]);
    expect(state.activeEnv).toBe("prod");
    expect(state.envVariables).toEqual([
      {
        id: "env-prod-0",
        key: "BASE_URL",
        value: "https://imported.example",
        layer: "prod",
        enabled: true,
      },
    ]);
    expect(state.workspace).toEqual({
      schema_version: 1,
      id: "ws_imported",
      name: "imported-workspace",
      ai_policy: "cloud_allowed",
      path: "/tmp/imported-ws",
    });
    expect(state.teamVault).toEqual(
      vaultStatus({ exists: true, unlocked: true, secretNames: ["TEAM_KEY"] }),
    );
    expect(state.teamVaultSecrets).toEqual([secretEntry("TEAM_KEY", "••••••••4321")]);
    expect(state.teamVaultError).toBeNull();
  });

  it("importBundle keeps the success message when refresh calls reject or return undefined", async () => {
    const previousWorkspace = useWorkspaceStore.getState().workspace;
    const previousTree = [
      { id: "req-old", kind: "request" as const, name: "Old", protocol: "http" as const, method: "GET", url: "https://old.example", tags: [] },
    ];
    useWorkspaceStore.setState({ tree: previousTree });
    api.importTeamBundle.mockResolvedValueOnce(
      bundleSummary({
        path: "/tmp/reject.json",
        fileCount: 3,
        includedVault: false,
        bytes: 300,
      }),
    );
    api.listWorkspaceTree.mockRejectedValueOnce(new Error("tree refresh failed"));
    api.openRadomeWorkspace.mockRejectedValueOnce(new Error("workspace refresh failed"));
    api.loadWorkspaceEnvironments.mockRejectedValueOnce(new Error("env refresh failed"));
    api.teamVaultStatus.mockRejectedValueOnce(new Error("vault refresh failed"));

    await expect(
      useWorkspaceStore.getState().importBundle("/tmp/reject.json", false, false),
    ).resolves.toBeUndefined();

    let state = useWorkspaceStore.getState();
    expect(state.bundleBusy).toBe(false);
    expect(state.bundleError).toBeNull();
    expect(state.bundleMessage).toBe(
      "Imported 3 files -> /tmp/reject.json (300 bytes); vault not imported",
    );
    expect(state.tree).toEqual(previousTree);
    expect(state.workspace).toEqual(previousWorkspace);
    expect(state.envError).toBe("env refresh failed");
    expect(state.teamVaultError).toBe("vault refresh failed");

    api.importTeamBundle.mockResolvedValueOnce(
      bundleSummary({
        path: "/tmp/undefined.json",
        fileCount: 2,
        includedVault: false,
        bytes: 200,
      }),
    );
    api.listWorkspaceTree.mockResolvedValueOnce(undefined as never);
    api.openRadomeWorkspace.mockResolvedValueOnce(undefined as never);
    api.loadWorkspaceEnvironments.mockResolvedValueOnce(undefined as never);
    api.teamVaultStatus.mockResolvedValueOnce(undefined as never);

    await expect(
      useWorkspaceStore.getState().importBundle("/tmp/undefined.json", false, false),
    ).resolves.toBeUndefined();

    state = useWorkspaceStore.getState();
    expect(state.bundleBusy).toBe(false);
    expect(state.bundleError).toBeNull();
    expect(state.bundleMessage).toBe(
      "Imported 2 files -> /tmp/undefined.json (200 bytes); vault not imported",
    );
    expect(state.tree).toEqual(previousTree);
    expect(state.workspace).toEqual(previousWorkspace);
  });

  it("importBundle stores errors without throwing", async () => {
    api.importTeamBundle.mockRejectedValueOnce(new Error("mock: team bundle not found: /tmp/x.json"));
    await expect(
      useWorkspaceStore.getState().importBundle("/tmp/x.json", false, false),
    ).resolves.toBeUndefined();
    const state = useWorkspaceStore.getState();
    expect(state.bundleBusy).toBe(false);
    expect(state.bundleMessage).toBeNull();
    expect(state.bundleError).toBe("mock: team bundle not found: /tmp/x.json");
  });
});

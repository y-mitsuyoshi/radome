// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import * as tauri from "../lib/tauri";
import type { WorkspaceConfigDto, WorkspaceListDto } from "../lib/types";
import { useWorkspaceStore } from "./useWorkspaceStore";

const defaultWorkspace: WorkspaceConfigDto = {
  schema_version: 1,
  id: "ws_local_default",
  name: "radome-workspace",
  ai_policy: "local_only",
  path: "./workspace",
};

function listDto(overrides: Partial<WorkspaceListDto> = {}): WorkspaceListDto {
  return {
    activePath: "/ws/b",
    current: {
      schema_version: 1,
      id: "ws_b",
      name: "Beta",
      ai_policy: "local_only",
      path: "/ws/b",
    },
    workspaces: [
      { path: "/ws/a", name: "Alpha", available: true },
      { path: "/ws/b", name: "Beta", available: true },
    ],
    ...overrides,
  };
}

const emptyVaultStatus = {
  exists: true,
  unlocked: true,
  secretCount: 0,
  vaultPath: ".radome/secrets.vault.enc",
  kdfSummary: "Argon2id",
};

const teamPolicy = {
  teamName: "Team",
  organization: "Org",
  aiPolicy: "local_only" as const,
  requireProdConfirmation: true,
  productionEnvNames: ["prod"],
  defaultHeaders: [] as Array<[string, string]>,
  sharedNotes: "",
};

function stubLoadInitialDependencies(): void {
  vi.spyOn(tauri, "listWorkspaceTree").mockResolvedValue([]);
  vi.spyOn(tauri, "listVaultSecrets").mockResolvedValue([]);
  vi.spyOn(tauri, "getVaultStatus").mockResolvedValue(emptyVaultStatus);
  vi.spyOn(tauri, "getTeamPolicy").mockResolvedValue(teamPolicy);
  vi.spyOn(tauri, "listEnvironments").mockResolvedValue([]);
}

beforeEach(() => {
  useWorkspaceStore.setState({
    workspace: { ...defaultWorkspace },
    workspaceReady: false,
    startupStatus: "",
    workspaces: [],
    workspaceListError: null,
    tree: [],
    activeEnv: "dev",
    vaultStatus: null,
    vaultSecrets: [],
    teamPolicy: { ...teamPolicy, defaultHeaders: [] },
  });
});

afterEach(() => {
  vi.restoreAllMocks();
});

describe("useWorkspaceStore.refreshWorkspaces", () => {
  it("stores fetched workspaces and clears any previous error", async () => {
    vi.spyOn(tauri, "listWorkspaces").mockResolvedValue(listDto());
    useWorkspaceStore.setState({ workspaceListError: "stale error" });

    await useWorkspaceStore.getState().refreshWorkspaces();

    const state = useWorkspaceStore.getState();
    expect(state.workspaces).toEqual(listDto().workspaces);
    expect(state.workspaceListError).toBeNull();
  });

  it("records workspaceListError and resolves when listing fails", async () => {
    vi.spyOn(tauri, "listWorkspaces").mockRejectedValue(new Error("list offline"));

    await expect(useWorkspaceStore.getState().refreshWorkspaces()).resolves.toBeUndefined();

    expect(useWorkspaceStore.getState().workspaceListError).toBe("list offline");
  });
});

describe("useWorkspaceStore.loadInitialWorkspace", () => {
  it("hydrates current workspace and saved workspaces from listWorkspaces", async () => {
    const listSpy = vi.spyOn(tauri, "listWorkspaces").mockResolvedValue(listDto());
    stubLoadInitialDependencies();

    await useWorkspaceStore.getState().loadInitialWorkspace();

    const state = useWorkspaceStore.getState();
    expect(listSpy).toHaveBeenCalled();
    expect(state.workspaceReady).toBe(true);
    expect(state.workspace).toEqual({
      schema_version: 1,
      id: "ws_b",
      name: "Beta",
      ai_policy: "local_only",
      path: "/ws/b",
    });
    expect(state.workspaces).toEqual(listDto().workspaces);
    expect(state.workspaceListError).toBeNull();
  });

  it("falls back to activePath when current workspace has no path", async () => {
    vi.spyOn(tauri, "listWorkspaces").mockResolvedValue(
      listDto({
        activePath: "/ws/from-active",
        current: {
          schema_version: 1,
          id: "ws_c",
          name: "Gamma",
          ai_policy: "cloud_allowed",
        },
      }),
    );
    stubLoadInitialDependencies();

    await useWorkspaceStore.getState().loadInitialWorkspace();

    expect(useWorkspaceStore.getState().workspace).toEqual({
      schema_version: 1,
      id: "ws_c",
      name: "Gamma",
      ai_policy: "cloud_allowed",
      path: "/ws/from-active",
    });
  });

  it("keeps the existing workspace when listWorkspaces returns current: null", async () => {
    vi.spyOn(tauri, "listWorkspaces").mockResolvedValue(
      listDto({ activePath: null, current: null, workspaces: [] }),
    );
    stubLoadInitialDependencies();

    await useWorkspaceStore.getState().loadInitialWorkspace();

    const state = useWorkspaceStore.getState();
    expect(state.workspace).toEqual(defaultWorkspace);
    expect(state.workspaces).toEqual([]);
    expect(state.workspaceReady).toBe(true);
  });
});

describe("useWorkspaceStore.switchWorkspace", () => {
  it("opens the workspace and refreshes tree, environments, vault, policy, and list", async () => {
    const openSpy = vi.spyOn(tauri, "openRadomeWorkspace").mockResolvedValue({
      schema_version: 1,
      id: "ws_b",
      name: "Beta",
      ai_policy: "local_only",
    });
    const tree = [
      {
        id: "req-1",
        kind: "request" as const,
        name: "Ping",
        protocol: "http" as const,
        method: "GET",
        url: "https://example.test/ping",
        tags: [],
      },
    ];
    const treeSpy = vi.spyOn(tauri, "listWorkspaceTree").mockResolvedValue(tree);
    const envSpy = vi.spyOn(tauri, "listEnvironments").mockResolvedValue([]);
    const vaultSpy = vi.spyOn(tauri, "getVaultStatus").mockResolvedValue(emptyVaultStatus);
    const policySpy = vi.spyOn(tauri, "getTeamPolicy").mockResolvedValue(teamPolicy);
    const listSpy = vi.spyOn(tauri, "listWorkspaces").mockResolvedValue(listDto());

    await useWorkspaceStore.getState().switchWorkspace("/ws/b");

    expect(openSpy).toHaveBeenCalledWith("/ws/b");
    expect(treeSpy).toHaveBeenCalled();
    expect(envSpy).toHaveBeenCalled();
    expect(vaultSpy).toHaveBeenCalled();
    expect(policySpy).toHaveBeenCalled();
    expect(listSpy).toHaveBeenCalled();

    const state = useWorkspaceStore.getState();
    expect(state.workspace.name).toBe("Beta");
    expect(state.workspace.path).toBe("/ws/b");
    expect(state.tree).toEqual(tree);
    expect(state.workspaces).toEqual(listDto().workspaces);
    expect(state.workspaceListError).toBeNull();
  });

  it("records workspaceListError and rethrows when opening fails", async () => {
    vi.spyOn(tauri, "openRadomeWorkspace").mockRejectedValue(new Error("workspace missing"));

    await expect(useWorkspaceStore.getState().switchWorkspace("/ws/missing")).rejects.toThrow(
      "workspace missing",
    );

    expect(useWorkspaceStore.getState().workspaceListError).toBe("workspace missing");
    expect(useWorkspaceStore.getState().workspace).toEqual(defaultWorkspace);
  });
});

describe("useWorkspaceStore.removeWorkspace", () => {
  it("updates saved workspaces from the returned list and clears errors", async () => {
    const remaining = listDto({
      workspaces: [{ path: "/ws/a", name: "Alpha", available: true }],
    });
    const removeSpy = vi.spyOn(tauri, "removeWorkspaceEntry").mockResolvedValue(remaining);
    useWorkspaceStore.setState({ workspaceListError: "stale error" });

    await useWorkspaceStore.getState().removeWorkspace("/ws/b");

    expect(removeSpy).toHaveBeenCalledWith("/ws/b");
    expect(useWorkspaceStore.getState().workspaces).toEqual(remaining.workspaces);
    expect(useWorkspaceStore.getState().workspaceListError).toBeNull();
  });

  it("records workspaceListError and rethrows when removal fails", async () => {
    vi.spyOn(tauri, "removeWorkspaceEntry").mockRejectedValue(new Error("cannot remove"));

    await expect(useWorkspaceStore.getState().removeWorkspace("/ws/a")).rejects.toThrow(
      "cannot remove",
    );

    expect(useWorkspaceStore.getState().workspaceListError).toBe("cannot remove");
  });
});

describe("useWorkspaceStore.initWorkspace", () => {
  it("sets the workspace and refreshes tree, environments, vault, policy, and list", async () => {
    const initSpy = vi.spyOn(tauri, "initRadomeWorkspace").mockResolvedValue({
      schema_version: 1,
      id: "ws_new",
      name: "New WS",
      ai_policy: "disabled",
      path: "/ws/new",
    });
    const treeSpy = vi.spyOn(tauri, "listWorkspaceTree").mockResolvedValue([]);
    const envSpy = vi.spyOn(tauri, "listEnvironments").mockResolvedValue([]);
    const vaultSpy = vi.spyOn(tauri, "getVaultStatus").mockResolvedValue(emptyVaultStatus);
    const policySpy = vi.spyOn(tauri, "getTeamPolicy").mockResolvedValue(teamPolicy);
    const listSpy = vi.spyOn(tauri, "listWorkspaces").mockResolvedValue(
      listDto({ activePath: "/ws/new" }),
    );

    await useWorkspaceStore.getState().initWorkspace("/ws/new", "New WS");

    expect(initSpy).toHaveBeenCalledWith("/ws/new", "New WS");
    expect(treeSpy).toHaveBeenCalled();
    expect(envSpy).toHaveBeenCalled();
    expect(vaultSpy).toHaveBeenCalled();
    expect(policySpy).toHaveBeenCalled();
    expect(listSpy).toHaveBeenCalled();

    const state = useWorkspaceStore.getState();
    expect(state.workspace).toEqual({
      schema_version: 1,
      id: "ws_new",
      name: "New WS",
      ai_policy: "disabled",
      path: "/ws/new",
    });
    expect(state.workspaces).toEqual(listDto().workspaces);
  });

  it("rethrows when init fails and leaves the current workspace unchanged", async () => {
    vi.spyOn(tauri, "initRadomeWorkspace").mockRejectedValue(new Error("init failed"));

    await expect(useWorkspaceStore.getState().initWorkspace("/ws/new", "New")).rejects.toThrow(
      "init failed",
    );

    expect(useWorkspaceStore.getState().workspace).toEqual(defaultWorkspace);
  });
});

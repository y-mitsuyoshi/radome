// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import * as tauri from "../lib/tauri";
import { useRadomeStore } from "../store/useRadomeStore";
import { useWorkspaceStore } from "../store/useWorkspaceStore";
import { Sidebar } from "./Sidebar";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let mounted: Array<{ root: Root; container: HTMLDivElement }> = [];

function mountSidebar(): HTMLDivElement {
  const container = document.createElement("div");
  document.body.appendChild(container);
  const root = createRoot(container);
  act(() => {
    root.render(<Sidebar />);
  });
  mounted.push({ root, container });
  return container;
}

async function flushAsync(): Promise<void> {
  await act(async () => {
    for (let i = 0; i < 5; i += 1) {
      await Promise.resolve();
    }
  });
}

function setInputValue(input: HTMLInputElement, value: string): void {
  const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set;
  act(() => {
    setter?.call(input, value);
    input.dispatchEvent(new Event("input", { bubbles: true }));
    input.dispatchEvent(new Event("change", { bubbles: true }));
  });
}

function pathInput(container: HTMLElement): HTMLInputElement {
  const input = container.querySelector('[aria-label="Workspace path"]');
  if (!input) {
    throw new Error("Workspace path input not found");
  }
  return input as HTMLInputElement;
}

function nameInput(container: HTMLElement): HTMLInputElement {
  const input = container.querySelector('[aria-label="Workspace name"]');
  if (!input) {
    throw new Error("Workspace name input not found");
  }
  return input as HTMLInputElement;
}

const refreshSpy = vi.fn(async () => {});
const switchSpy = vi.fn(async (_path: string) => {});
const removeSpy = vi.fn(async (_path: string) => {});
const openSpy = vi.fn(async (_path: string) => {});
const initSpy = vi.fn(async (_path: string, _name: string) => {});

const sampleWorkspace = {
  schema_version: 1,
  id: "ws_a",
  name: "Alpha",
  ai_policy: "local_only" as const,
  path: "/ws/a",
};

const sampleWorkspaces = [
  { path: "/ws/a", name: "Alpha", available: true },
  { path: "/ws/b", name: "Beta", available: false },
];

function byTestId<T extends Element = HTMLElement>(container: HTMLElement, id: string): T {
  const el = container.querySelector(`[data-testid="${id}"]`);
  if (!el) {
    throw new Error(`Element with data-testid="${id}" not found`);
  }
  return el as T;
}

function openSwitcher(container: HTMLElement): void {
  act(() => {
    byTestId<HTMLButtonElement>(container, "workspace-switcher-toggle").click();
  });
}

beforeEach(() => {
  refreshSpy.mockReset().mockResolvedValue(undefined);
  switchSpy.mockReset().mockResolvedValue(undefined);
  removeSpy.mockReset().mockResolvedValue(undefined);
  openSpy.mockReset().mockResolvedValue(undefined);
  initSpy.mockReset().mockResolvedValue(undefined);
  useRadomeStore.setState({ history: [] });
  useWorkspaceStore.setState({
    workspace: { ...sampleWorkspace },
    workspaces: sampleWorkspaces.map((entry) => ({ ...entry })),
    workspaceListError: null,
    locale: "en",
    sidebarFilter: "",
    tree: [],
    refreshWorkspaces: refreshSpy,
    switchWorkspace: switchSpy,
    removeWorkspace: removeSpy,
    openWorkspace: openSpy,
    initWorkspace: initSpy,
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
  vi.restoreAllMocks();
});

describe("Sidebar workspace switcher", () => {
  it("opens the switcher panel, lists entries, and marks the active workspace", async () => {
    const container = mountSidebar();
    await flushAsync();

    expect(refreshSpy).toHaveBeenCalledTimes(1);

    const toggle = byTestId<HTMLButtonElement>(container, "workspace-switcher-toggle");
    expect(toggle.getAttribute("aria-expanded")).toBe("false");
    expect(container.querySelector('[data-testid="workspace-switcher-panel"]')).toBeNull();

    openSwitcher(container);
    await flushAsync();

    expect(toggle.getAttribute("aria-expanded")).toBe("true");
    expect(refreshSpy).toHaveBeenCalledTimes(2);

    const panel = byTestId(container, "workspace-switcher-panel");
    expect(panel.textContent).toContain("Alpha");
    expect(panel.textContent).toContain("Beta");
    expect(panel.textContent).toContain("/ws/a");
    expect(panel.textContent).toContain("/ws/b");

    const activeItem = byTestId<HTMLButtonElement>(container, "workspace-item-0");
    expect(activeItem.disabled).toBe(true);
    expect(activeItem.getAttribute("aria-current")).toBe("page");
    expect(activeItem.textContent).toContain("Active");

    const inactiveItem = byTestId<HTMLButtonElement>(container, "workspace-item-1");
    expect(inactiveItem.disabled).toBe(false);
    expect(inactiveItem.getAttribute("aria-current")).toBeNull();
    expect(inactiveItem.textContent).toContain("Missing");

    const activeRemove = byTestId<HTMLButtonElement>(container, "workspace-remove-0");
    expect(activeRemove.disabled).toBe(true);
    const inactiveRemove = byTestId<HTMLButtonElement>(container, "workspace-remove-1");
    expect(inactiveRemove.disabled).toBe(false);
  });

  it("calls switchWorkspace for a non-active entry and closes the panel", async () => {
    const container = mountSidebar();
    await flushAsync();
    openSwitcher(container);
    await flushAsync();

    act(() => {
      byTestId<HTMLButtonElement>(container, "workspace-item-1").click();
    });
    await flushAsync();

    expect(switchSpy).toHaveBeenCalledWith("/ws/b");
    expect(container.querySelector('[data-testid="workspace-switcher-panel"]')).toBeNull();
  });

  it("shows switch errors in the alert region and keeps the panel open", async () => {
    switchSpy.mockRejectedValueOnce(new Error("switch failed"));
    const container = mountSidebar();
    await flushAsync();
    openSwitcher(container);
    await flushAsync();

    act(() => {
      byTestId<HTMLButtonElement>(container, "workspace-item-1").click();
    });
    await flushAsync();

    expect(switchSpy).toHaveBeenCalledWith("/ws/b");
    expect(container.querySelector('[role="alert"]')?.textContent).toContain("switch failed");
    expect(byTestId(container, "workspace-switcher-panel")).not.toBeNull();
  });

  it("calls removeWorkspace for non-active entries only", async () => {
    const container = mountSidebar();
    await flushAsync();
    openSwitcher(container);
    await flushAsync();

    expect(byTestId<HTMLButtonElement>(container, "workspace-remove-0").disabled).toBe(true);
    act(() => {
      byTestId<HTMLButtonElement>(container, "workspace-remove-1").click();
    });
    await flushAsync();

    expect(removeSpy).toHaveBeenCalledTimes(1);
    expect(removeSpy).toHaveBeenCalledWith("/ws/b");
  });

  it("shows remove errors in the alert region", async () => {
    removeSpy.mockRejectedValueOnce(new Error("cannot remove entry"));
    const container = mountSidebar();
    await flushAsync();
    openSwitcher(container);
    await flushAsync();

    act(() => {
      byTestId<HTMLButtonElement>(container, "workspace-remove-1").click();
    });
    await flushAsync();

    expect(container.querySelector('[role="alert"]')?.textContent).toContain("cannot remove entry");
  });

  it("reveals the new workspace form and fills the path via pickWorkspaceDirectory", async () => {
    const browseSpy = vi
      .spyOn(tauri, "pickWorkspaceDirectory")
      .mockResolvedValue("/picked/dir");
    const container = mountSidebar();
    await flushAsync();
    openSwitcher(container);
    await flushAsync();

    act(() => {
      byTestId<HTMLButtonElement>(container, "workspace-new").click();
    });
    await flushAsync();

    expect(container.querySelector('[data-testid="workspace-switcher-panel"]')).toBeNull();
    const pathInput = container.querySelector(
      '[aria-label="Workspace path"]',
    ) as HTMLInputElement | null;
    const nameInput = container.querySelector(
      '[aria-label="Workspace name"]',
    ) as HTMLInputElement | null;
    expect(pathInput).not.toBeNull();
    expect(nameInput).not.toBeNull();

    act(() => {
      byTestId<HTMLButtonElement>(container, "workspace-browse").click();
    });
    await flushAsync();

    expect(browseSpy).toHaveBeenCalledTimes(1);
    expect(pathInput?.value).toBe("/picked/dir");
  });

  it("starts the new-workspace form empty, blocks blank paths, and submits trimmed values", async () => {
    const container = mountSidebar();
    await flushAsync();
    openSwitcher(container);
    await flushAsync();

    act(() => {
      byTestId<HTMLButtonElement>(container, "workspace-new").click();
    });
    await flushAsync();

    expect(container.querySelector('[data-testid="workspace-switcher-panel"]')).toBeNull();
    const path = pathInput(container);
    const name = nameInput(container);
    expect(path.value).toBe("");
    expect(name.value).toBe("");
    expect(byTestId(container, "workspace-init-hint").textContent).toContain(
      "Folder path on the machine running Radome",
    );
    expect(byTestId<HTMLButtonElement>(container, "workspace-submit").disabled).toBe(true);

    setInputValue(path, "   ");
    setInputValue(name, "  New WS  ");
    expect(byTestId<HTMLButtonElement>(container, "workspace-submit").disabled).toBe(true);

    setInputValue(path, "  /ws/new  ");
    expect(byTestId<HTMLButtonElement>(container, "workspace-submit").disabled).toBe(false);

    act(() => {
      byTestId<HTMLButtonElement>(container, "workspace-submit").click();
    });
    await flushAsync();

    expect(initSpy).toHaveBeenCalledTimes(1);
    expect(initSpy).toHaveBeenCalledWith("/ws/new", "New WS");
    expect(container.querySelector('[data-testid="workspace-submit"]')).toBeNull();
    expect(container.querySelector('[aria-label="Workspace path"]')).toBeNull();
  });

  it("opens the open-path form empty and calls openWorkspace with the trimmed path", async () => {
    const container = mountSidebar();
    await flushAsync();
    openSwitcher(container);
    await flushAsync();

    act(() => {
      byTestId<HTMLButtonElement>(container, "workspace-open").click();
    });
    await flushAsync();

    expect(container.querySelector('[data-testid="workspace-init-hint"]')).toBeNull();
    expect(container.querySelector('[aria-label="Workspace name"]')).toBeNull();
    const path = pathInput(container);
    expect(path.value).toBe("");
    expect(byTestId<HTMLButtonElement>(container, "workspace-submit").disabled).toBe(true);

    setInputValue(path, "  /ws/other  ");
    act(() => {
      byTestId<HTMLButtonElement>(container, "workspace-submit").click();
    });
    await flushAsync();

    expect(openSpy).toHaveBeenCalledTimes(1);
    expect(openSpy).toHaveBeenCalledWith("/ws/other");
    expect(container.querySelector('[data-testid="workspace-submit"]')).toBeNull();
  });

  it("shows init errors in the modal alert region, keeps the modal open, and closes on cancel", async () => {
    initSpy.mockRejectedValueOnce(
      new Error("a Radome workspace already exists at /ws/new; open it instead"),
    );
    const container = mountSidebar();
    await flushAsync();
    openSwitcher(container);
    await flushAsync();

    act(() => {
      byTestId<HTMLButtonElement>(container, "workspace-new").click();
    });
    await flushAsync();

    setInputValue(pathInput(container), "/ws/new");
    act(() => {
      byTestId<HTMLButtonElement>(container, "workspace-submit").click();
    });
    await flushAsync();

    expect(initSpy).toHaveBeenCalledWith("/ws/new", "");
    expect(container.querySelector('[role="alert"]')?.textContent).toContain("already exists");
    expect(byTestId(container, "workspace-submit")).not.toBeNull();

    act(() => {
      byTestId<HTMLButtonElement>(container, "workspace-cancel").click();
    });
    await flushAsync();

    expect(container.querySelector('[data-testid="workspace-submit"]')).toBeNull();
    expect(container.querySelector('[role="alert"]')).toBeNull();
  });

  it("shows workspaceListError in the panel alert region", async () => {
    useWorkspaceStore.setState({ workspaceListError: "workspace list offline" });
    const container = mountSidebar();
    await flushAsync();
    openSwitcher(container);
    await flushAsync();

    expect(container.querySelector('[role="alert"]')?.textContent).toContain(
      "workspace list offline",
    );
  });

  it("does not show stale workspaceListError in the new/open workspace modal", async () => {
    useWorkspaceStore.setState({ workspaceListError: "workspace list offline" });
    const container = mountSidebar();
    await flushAsync();
    openSwitcher(container);
    await flushAsync();

    act(() => {
      byTestId<HTMLButtonElement>(container, "workspace-new").click();
    });
    await flushAsync();

    expect(container.querySelector('[role="alert"]')).toBeNull();
    expect(container.querySelector('[aria-label="Workspace path"]')).not.toBeNull();

    act(() => {
      byTestId<HTMLButtonElement>(container, "workspace-cancel").click();
    });
    await flushAsync();
    openSwitcher(container);
    await flushAsync();

    expect(container.querySelector('[role="alert"]')?.textContent).toContain(
      "workspace list offline",
    );
  });

  it("treats trailing-separator variants as the same active workspace path", async () => {
    useWorkspaceStore.setState({
      workspace: { ...sampleWorkspace, path: "/ws/a/" },
    });
    const container = mountSidebar();
    await flushAsync();
    openSwitcher(container);
    await flushAsync();

    const activeItem = byTestId<HTMLButtonElement>(container, "workspace-item-0");
    expect(activeItem.disabled).toBe(true);
    expect(activeItem.getAttribute("aria-current")).toBe("page");
    expect(byTestId<HTMLButtonElement>(container, "workspace-remove-0").disabled).toBe(true);
  });
});

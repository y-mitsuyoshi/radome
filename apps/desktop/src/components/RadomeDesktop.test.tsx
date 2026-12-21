// @vitest-environment jsdom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { App } from "../App";
import * as tauri from "../lib/tauri";
import { useRadomeStore } from "../store/useRadomeStore";
import { useWorkspaceStore } from "../store/useWorkspaceStore";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let mounted: Array<{ root: Root; container: HTMLDivElement }> = [];

function mountApp() {
  const container = document.createElement("div");
  document.body.appendChild(container);
  const root = createRoot(container);
  act(() => {
    root.render(<App />);
  });
  mounted.push({ root, container });
  return container;
}

async function flushAsync(): Promise<void> {
  await act(async () => {
    await Promise.resolve();
    await Promise.resolve();
    await Promise.resolve();
    await Promise.resolve();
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

beforeEach(() => {
  useRadomeStore.setState({
    protocol: "http",
    method: "GET",
    url: "https://dev.local/v1/health",
    headers: [{ id: "hdr-1", name: "Accept", value: "application/json", enabled: true }],
    body: '{\n  "hello": "radome"\n}',
    bodyMode: "json",
    auth: { type: "none" },
    tls: {
      caCertPath: "",
      clientCertPath: "",
      clientKeyPath: "",
      dangerSkipVerifyForHost: null,
    },
    isSending: false,
    error: null,
    response: null,
    assertionResults: [],
    history: [],
    diffBaselineId: null,
  });
  useWorkspaceStore.setState({
    workspace: {
      schema_version: 1,
      id: "ws_test",
      name: "test-workspace",
      ai_policy: "local_only",
      path: "./test",
    },
    activeEnv: "dev",
    environments: [],
    envVariables: [
      { id: "ev-1", key: "BASE_URL", value: "https://api.example.invalid", layer: "base", enabled: true },
      { id: "ev-2", key: "BASE_URL", value: "http://mock.invalid", layer: "dev", enabled: true },
      { id: "ev-3", key: "BASE_URL", value: "https://staging.example.invalid", layer: "staging", enabled: true },
      { id: "ev-4", key: "BASE_URL", value: "https://prod.example.invalid", layer: "prod", enabled: true },
      { id: "ev-5", key: "API_VERSION", value: "v1", layer: "base", enabled: true },
    ],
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
    commandPaletteOpen: false,
    envDrawerOpen: false,
    toolsDrawerOpen: false,
    aiDrawerOpen: false,
    aiProvider: "ollama",
    aiEndpoint: "http://127.0.0.1:11434/api/chat",
    aiModel: "llama3.2",
    aiSchemaOnly: false,
    aiRawPrompt: "",
    aiScrubPreview: null,
    aiApprovedForPreview: false,
    aiError: null,
    aiBusy: false,
    aiResult: null,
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

describe("Radome Desktop UI M1-M6", () => {
  it("keeps the pooled CodeMirror 6 EditorView mounted across Headers/Body/Auth/Scripts tab switches", async () => {
    const container = mountApp();
    await flushAsync();

    // Even on Headers tab initially, the pooled CM6 host exists (CSS-hidden) with a single .cm-editor
    const initialEditors = container.querySelectorAll(".cm-editor");
    expect(initialEditors).toHaveLength(1);
    const editorEl = initialEditors[0];
    expect(editorEl?.parentElement?.className).toContain("hidden");

    // Switch to Body tab -> same DOM instance becomes visible
    act(() => {
      findButton(container, "Body").click();
    });
    expect(container.querySelectorAll(".cm-editor")).toHaveLength(1);
    expect(container.querySelector(".cm-editor")).toBe(editorEl);
    expect(editorEl?.parentElement?.className).toContain("block");

    // Switch to Headers, Auth, Scripts, then back to Body -> identical EditorView DOM node throughout
    for (const tabLabel of ["Headers (", "Auth", "Scripts", "Body"]) {
      act(() => {
        findButton(container, tabLabel, tabLabel === "Auth" || tabLabel === "Body" || tabLabel === "Scripts").click();
      });
      expect(container.querySelectorAll(".cm-editor")).toHaveLength(1);
      expect(container.querySelector(".cm-editor")).toBe(editorEl);
    }
  });

  it("switches cleanly across HTTP, GraphQL, gRPC, WebSocket, SSE, and MCP protocols", async () => {
    const container = mountApp();
    await flushAsync();

    act(() => {
      findButton(container, "GraphQL").click();
    });
    expect(container.querySelector('[aria-label="GraphQL Query"]')).not.toBeNull();

    act(() => {
      findButton(container, "gRPC").click();
    });
    expect(container.querySelector('[aria-label="gRPC Service"]')).not.toBeNull();

    act(() => {
      findButton(container, "WebSocket").click();
    });
    expect(container.querySelector('[aria-label="WebSocket URL"]')).not.toBeNull();

    act(() => {
      findButton(container, "SSE").click();
    });
    expect(container.textContent).toContain("LLM Chunk Combiner");

    act(() => {
      findButton(container, "MCP").click();
    });
    expect(container.querySelector('[aria-label="MCP Transport"]')).not.toBeNull();
  });

  it("displays persistent per-host TLS verification bypass warning badge only for matching host", async () => {
    const container = mountApp();
    await flushAsync();

    expect(container.querySelector('[data-testid="tls-warning-badge"]')).toBeNull();

    act(() => {
      findButton(container, "Auth", true).click();
    });
    const checkbox = container.querySelector(
      '[aria-label="Allow insecure TLS verification bypass for host"]',
    ) as HTMLInputElement | null;
    expect(checkbox).not.toBeNull();

    act(() => {
      checkbox?.click();
    });

    const badge = container.querySelector('[data-testid="tls-warning-badge"]');
    expect(badge).not.toBeNull();
    expect(badge?.textContent).toContain("TLS VERIFY DISABLED (dev.local)");

    // Changing URL to another host removes the active warning for that host
    const urlInput = container.querySelector('[aria-label="Request URL"]') as HTMLInputElement;
    act(() => {
      setInputValue(urlInput, "https://other.example.com/v1");
    });
    expect(container.querySelector('[data-testid="tls-warning-badge"]')).toBeNull();
  });

  it("gates MCP stdio execution behind an explicit command-hash trust approval modal", async () => {
    const container = mountApp();
    await flushAsync();

    act(() => {
      findButton(container, "MCP").click();
    });

    await act(async () => {
      findButton(container, "Connect & List Tools").click();
      await Promise.resolve();
      await Promise.resolve();
    });
    await flushAsync();

    const modal = container.querySelector('[aria-label="MCP stdio Trust Approval"]');
    expect(modal).not.toBeNull();
    expect(modal?.textContent).toContain("SHA-256:");

    await act(async () => {
      findButton(container, "Trust Command Hash & Start").click();
      await Promise.resolve();
      await Promise.resolve();
    });
    await flushAsync();

    expect(container.querySelector('[aria-label="MCP stdio Trust Approval"]')).toBeNull();
    expect(container.textContent).toContain("workspace_search");
  });

  it("enforces AI workspace policy disabled/local_only gating and requires Dry-Run SecretScrubber approval", async () => {
    const container = mountApp();
    await flushAsync();

    act(() => {
      findButton(container, "AI").click();
    });
    expect(container.querySelector('[aria-label="BYOK AI Assistant"]')).not.toBeNull();

    // 1. Policy = disabled blocks dry-run preview
    const policySelect = container.querySelector(
      '[aria-label="Workspace AI Policy"]',
    ) as HTMLSelectElement;
    act(() => {
      setSelectValue(policySelect, "disabled");
    });
    expect(container.textContent).toContain("AI features are disabled by workspace policy");
    const dryRunBtn = findButton(container, "Step 1: Dry-Run SecretScrubber Preview");
    expect(dryRunBtn.disabled).toBe(true);

    // 2. Policy = local_only blocks cloud OpenAI endpoint
    act(() => {
      setSelectValue(policySelect, "local_only");
    });
    const providerSelect = container.querySelector(
      '[aria-label="AI Provider"]',
    ) as HTMLSelectElement;
    act(() => {
      setSelectValue(providerSelect, "open_ai");
    });
    expect(container.textContent).toContain("blocks non-loopback endpoint");
    expect(findButton(container, "Step 1: Dry-Run SecretScrubber Preview").disabled).toBe(true);

    // 3. Policy = local_only allows loopback Ollama and scrubs secrets in Dry-Run preview
    act(() => {
      setSelectValue(providerSelect, "ollama");
    });
    const promptArea = container.querySelector(
      '[aria-label="AI Raw Prompt"]',
    ) as HTMLTextAreaElement;
    act(() => {
      setInputValue(
        promptArea,
        "Authorization: Bearer topsecret123\ntoken=sk-live1234567890abcdef",
      );
    });

    await act(async () => {
      findButton(container, "Step 1: Dry-Run SecretScrubber Preview").click();
      await Promise.resolve();
      await Promise.resolve();
    });
    await flushAsync();

    const preview = container.querySelector('[data-testid="ai-scrub-preview"]');
    expect(preview).not.toBeNull();
    expect(preview?.textContent).toContain("[REDACTED:HEADER]");
    expect(preview?.textContent).toContain("[REDACTED:TOKEN]");
    expect(preview?.textContent).toContain("2 redaction(s)");

    // Step 2 send button stays disabled until explicit approval checkbox is checked
    const sendBtn = findButton(container, "Step 2: Approve & Send Scrubbed Prompt");
    expect(sendBtn.disabled).toBe(true);

    const approveBox = container.querySelector(
      '[aria-label="Approve scrubbed prompt transmission"]',
    ) as HTMLInputElement;
    act(() => {
      approveBox.click();
    });
    expect(findButton(container, "Step 2: Approve & Send Scrubbed Prompt").disabled).toBe(false);

    // Changing auto-attached request context invalidates stale scrub preview when raw prompt is blank
    act(() => {
      setInputValue(promptArea, "");
    });
    await act(async () => {
      findButton(container, "Step 1: Dry-Run SecretScrubber Preview").click();
      await Promise.resolve();
      await Promise.resolve();
    });
    await flushAsync();
    expect(container.querySelector('[data-testid="ai-scrub-preview"]')).not.toBeNull();

    act(() => {
      useRadomeStore.setState({ url: "https://dev.local/v2/changed" });
    });
    expect(container.querySelector('[data-testid="ai-scrub-preview"]')).toBeNull();
    expect(container.textContent).toContain("context changed since the last scrub preview");

    // Pressing Escape closes the AI drawer
    act(() => {
      window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    });
    expect(container.querySelector('[aria-label="BYOK AI Assistant"]')).toBeNull();
  });

  it("renders Buffered (Range IPC) badge for 64-256 KiB payloads and sandboxed HTML iframe", async () => {
    useRadomeStore.setState({
      response: {
        executionId: "exec_medium",
        status: 200,
        finalUrl: "http://mock.invalid/mock-medium",
        headers: [["content-type", "text/html"]],
        totalBytes: 120_000,
        totalLines: 1500,
        sha256Hex: "b".repeat(64),
        timing: { ttfb_ms: 10, download_ms: 5, total_ms: 15, redirects_followed: 0 },
        isSpilled: false,
        previewText: null,
      },
    });

    const container = mountApp();
    await flushAsync();

    const badge = container.querySelector('[data-testid="payload-transfer-badge"]');
    expect(badge?.textContent).toBe("Buffered (Range IPC)");

    act(() => {
      findButton(container, "html", true).click();
    });
    const iframe = container.querySelector('iframe[title="Secure HTML Preview"]');
    expect(iframe).not.toBeNull();
    expect(iframe?.getAttribute("sandbox")).toBe("");
    expect(iframe?.getAttribute("srcdoc")).toContain("Buffered payload");
  });

  it("shows an empty-body message instead of the spilled message for 0-byte inline responses", async () => {
    useRadomeStore.setState({
      response: {
        executionId: "exec_empty",
        status: 204,
        finalUrl: "https://dev.local/v1/empty",
        headers: [["content-type", "text/html"]],
        totalBytes: 0,
        totalLines: 0,
        sha256Hex: "d".repeat(64),
        timing: { ttfb_ms: 5, download_ms: 1, total_ms: 6, redirects_followed: 0 },
        isSpilled: false,
        previewText: "",
      },
    });

    const container = mountApp();
    await flushAsync();

    expect(container.querySelector('[data-testid="payload-transfer-badge"]')?.textContent).toBe(
      "Inline",
    );
    act(() => {
      findButton(container, "html", true).click();
    });
    const srcdoc = container
      .querySelector('iframe[title="Secure HTML Preview"]')
      ?.getAttribute("srcdoc");
    expect(srcdoc).toContain("Response body is empty.");
    expect(srcdoc).not.toContain("spilled");
  });

  it("opens Command Palette on Ctrl/Cmd+K and masks Vault secrets until explicitly revealed", async () => {
    const container = mountApp();
    await flushAsync();

    act(() => {
      window.dispatchEvent(new KeyboardEvent("keydown", { key: "k", ctrlKey: true, bubbles: true }));
    });
    expect(container.querySelector('[aria-label="Command Palette"]')).not.toBeNull();

    // Open Vault & Env drawer and verify secrets are masked by default
    act(() => {
      findButton(container, "Open Environment & Vault Secrets").click();
    });
    await flushAsync();

    act(() => {
      findButton(container, "Vault Secrets").click();
    });
    await flushAsync();

    expect(container.textContent).toContain("API_TOKEN");
    expect(container.textContent).toContain("••••••••9876");
    expect(container.textContent).not.toContain("radome_demo_secret_token_9876");

    await act(async () => {
      findButton(container, "Reveal", true).click();
      await Promise.resolve();
      await Promise.resolve();
    });
    await flushAsync();

    expect(container.textContent).toContain("radome_demo_secret_token_9876");
  });

  it("reconfigures CodeMirrorPool language compartment on bodyMode switch without remounting EditorView", async () => {
    const container = mountApp();
    await flushAsync();

    act(() => {
      findButton(container, "Body", true).click();
    });
    const editorEl = container.querySelector(".cm-editor");
    const hostEl = container.querySelector("[data-cm-slot='body']");
    expect(hostEl?.getAttribute("data-cm-lang")).toBe("json");

    act(() => {
      findButton(container, "xml", true).click();
    });
    expect(container.querySelector(".cm-editor")).toBe(editorEl);
    expect(container.querySelector("[data-cm-slot='body']")?.getAttribute("data-cm-lang")).toBe(
      "plain",
    );
  });

  it("sends nested radome_script::ScriptContext JSON when clicking Test Run in Scripts tab", async () => {
    const spy = vi.spyOn(tauri, "runQuickJsScript");
    useRadomeStore.setState({
      method: "POST",
      url: "https://dev.local/v1/items",
      body: '{"x":1}',
      response: {
        executionId: "exec_script",
        status: 201,
        finalUrl: "https://dev.local/v1/items",
        headers: [["content-type", "application/json"]],
        totalBytes: 12,
        totalLines: 1,
        sha256Hex: "c".repeat(64),
        timing: { ttfb_ms: 4, download_ms: 2, total_ms: 6, redirects_followed: 0 },
        isSpilled: false,
        previewText: '{"id":"i1"}',
      },
    });
    try {
      const container = mountApp();
      await flushAsync();

      act(() => {
        findButton(container, "Scripts", true).click();
      });
      await act(async () => {
        findButton(container, "Test Run", true).click();
        await Promise.resolve();
        await Promise.resolve();
      });
      await flushAsync();

      expect(spy).toHaveBeenCalledTimes(1);
      const sentContext = JSON.parse(spy.mock.calls[0]?.[0]?.contextJson ?? "{}") as {
        request: { method: string; url: string; headers: Array<[string, string]>; body: string | null };
        response: { status: number; duration_ms: number; body_text: string } | null;
        env: Record<string, string>;
      };
      expect(sentContext.request).toEqual({
        method: "POST",
        url: "https://dev.local/v1/items",
        headers: [["Accept", "application/json"]],
        body: '{"x":1}',
      });
      expect(sentContext.response).toMatchObject({
        status: 201,
        duration_ms: 6,
        body_text: '{"id":"i1"}',
      });
      expect(sentContext.env.BASE_URL).toBe("http://mock.invalid");
    } finally {
      spy.mockRestore();
    }
  });

  it("derives Active Environment options from backend environments and persists selection asynchronously", async () => {
    const spy = vi.spyOn(tauri, "setActiveEnvironment").mockImplementation(async (name) => {
      const current = await tauri.loadWorkspaceEnvironments();
      return { activeEnv: name, environments: current.environments };
    });
    try {
      const container = mountApp();
      await flushAsync();

      const select = container.querySelector(
        '[aria-label="Active Environment"]',
      ) as HTMLSelectElement | null;
      expect(select).not.toBeNull();
      expect(Array.from(select?.options ?? []).map((o) => o.value)).toEqual([
        "base",
        "dev",
        "staging",
        "prod",
      ]);
      expect(select?.value).toBe("dev");
      expect(container.querySelector('[data-testid="header-active-env"]')?.textContent).toBe(
        "dev",
      );

      act(() => {
        setSelectValue(select as HTMLSelectElement, "staging");
      });
      await flushAsync();

      expect(spy).toHaveBeenCalledWith("staging");
      expect(useWorkspaceStore.getState().activeEnv).toBe("staging");
      expect(select?.value).toBe("staging");
      expect(container.querySelector('[data-testid="header-active-env"]')?.textContent).toBe(
        "staging",
      );
    } finally {
      spy.mockRestore();
    }
  });

  it("falls back to base/dev/staging/prod options when environments fail to load", async () => {
    const spy = vi
      .spyOn(tauri, "loadWorkspaceEnvironments")
      .mockRejectedValueOnce(new Error("unknown command"));
    try {
      const container = mountApp();
      await flushAsync();

      const select = container.querySelector(
        '[aria-label="Active Environment"]',
      ) as HTMLSelectElement | null;
      expect(Array.from(select?.options ?? []).map((o) => o.value)).toEqual([
        "base",
        "dev",
        "staging",
        "prod",
      ]);
      expect(select?.value).toBe("dev");
    } finally {
      spy.mockRestore();
    }
  });

  it("shows the third-party trademark disclaimer in the Tools and AI drawers", async () => {
    const container = mountApp();
    await flushAsync();

    act(() => {
      findButton(container, "Tools", true).click();
    });
    const toolsDisclaimer = container.querySelector(
      '[aria-label="Developer Tools Drawer"] [data-testid="third-party-trademark-disclaimer"]',
    );
    expect(toolsDisclaimer?.textContent).toContain(
      "Third-party names are trademarks of their respective owners. Radome is not affiliated with or endorsed by them.",
    );

    act(() => {
      window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    });
    expect(container.querySelector('[aria-label="Developer Tools Drawer"]')).toBeNull();

    act(() => {
      findButton(container, "AI").click();
    });
    const aiDisclaimer = container.querySelector(
      '[aria-label="BYOK AI Assistant"] [data-testid="third-party-trademark-disclaimer"]',
    );
    expect(aiDisclaimer?.textContent).toContain(
      "Third-party names are trademarks of their respective owners. Radome is not affiliated with or endorsed by them.",
    );
  });
});

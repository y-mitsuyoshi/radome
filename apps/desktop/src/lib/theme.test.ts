// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import { applyTheme, nextTheme, preferredTheme } from "./theme";

function stubMatchMedia(matches: boolean | undefined): void {
  if (matches === undefined) {
    vi.stubGlobal("matchMedia", undefined);
    return;
  }
  vi.stubGlobal(
    "matchMedia",
    vi.fn((query: string) => ({
      matches,
      media: query,
      onchange: null,
      addListener: vi.fn(),
      removeListener: vi.fn(),
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
      dispatchEvent: vi.fn(),
    })),
  );
}

afterEach(() => {
  vi.unstubAllGlobals();
  document.documentElement.className = "";
  document.documentElement.removeAttribute("style");
  delete document.documentElement.dataset.theme;
});

describe("preferredTheme", () => {
  it("returns light when the OS prefers light", () => {
    stubMatchMedia(true);
    expect(preferredTheme()).toBe("light");
  });

  it("returns dark when the OS prefers dark", () => {
    stubMatchMedia(false);
    expect(preferredTheme()).toBe("dark");
  });

  it("falls back to dark when matchMedia is unavailable", () => {
    stubMatchMedia(undefined);
    expect(preferredTheme()).toBe("dark");
  });
});

describe("applyTheme", () => {
  it("applies light theme to a root element", () => {
    const root = document.createElement("div");
    root.classList.add("dark");

    applyTheme("light", root);

    expect(root.classList.contains("light")).toBe(true);
    expect(root.classList.contains("dark")).toBe(false);
    expect(root.style.colorScheme).toBe("light");
    expect(root.dataset.theme).toBe("light");
  });

  it("applies dark theme to a root element", () => {
    const root = document.createElement("div");
    root.classList.add("light");

    applyTheme("dark", root);

    expect(root.classList.contains("dark")).toBe(true);
    expect(root.classList.contains("light")).toBe(false);
    expect(root.style.colorScheme).toBe("dark");
    expect(root.dataset.theme).toBe("dark");
  });

  it("defaults to document.documentElement and is a no-op for null roots", () => {
    applyTheme("light");
    expect(document.documentElement.classList.contains("light")).toBe(true);
    expect(document.documentElement.dataset.theme).toBe("light");

    applyTheme("dark");
    expect(document.documentElement.classList.contains("dark")).toBe(true);
    expect(document.documentElement.classList.contains("light")).toBe(false);

    expect(() => applyTheme("light", null)).not.toThrow();
  });
});

describe("nextTheme", () => {
  it("toggles between dark and light", () => {
    expect(nextTheme("dark")).toBe("light");
    expect(nextTheme("light")).toBe("dark");
  });
});

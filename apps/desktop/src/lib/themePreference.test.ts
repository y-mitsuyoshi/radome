// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  applyThemeToDocument,
  initialTheme,
  nextTheme,
  preferredTheme,
} from "./themePreference";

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
    expect(initialTheme()).toBe("light");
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

describe("applyThemeToDocument", () => {
  it("applies light theme classes, color-scheme and data-theme", () => {
    applyThemeToDocument("light");
    const root = document.documentElement;
    expect(root.classList.contains("radome-light")).toBe(true);
    expect(root.classList.contains("dark")).toBe(false);
    expect(root.style.colorScheme).toBe("light");
    expect(root.dataset.theme).toBe("light");
  });

  it("applies dark theme and removes radome-light", () => {
    document.documentElement.classList.add("radome-light");
    applyThemeToDocument("dark");
    const root = document.documentElement;
    expect(root.classList.contains("dark")).toBe(true);
    expect(root.classList.contains("radome-light")).toBe(false);
    expect(root.style.colorScheme).toBe("dark");
    expect(root.dataset.theme).toBe("dark");
  });

  it("is a no-op for a null root", () => {
    expect(() => applyThemeToDocument("light", null)).not.toThrow();
  });
});

describe("nextTheme", () => {
  it("toggles between dark and light", () => {
    expect(nextTheme("dark")).toBe("light");
    expect(nextTheme("light")).toBe("dark");
  });
});

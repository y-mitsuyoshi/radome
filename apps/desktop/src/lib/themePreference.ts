export type ThemePreference = "dark" | "light";

/**
 * Returns the operating-system preferred theme. Falls back to dark when
 * `matchMedia` is unavailable (e.g. jsdom tests or older webviews).
 */
export function preferredTheme(): ThemePreference {
  if (
    typeof window !== "undefined" &&
    typeof window.matchMedia === "function" &&
    window.matchMedia("(prefers-color-scheme: light)").matches
  ) {
    return "light";
  }
  return "dark";
}

/** Initial theme used by the workspace store on first load. */
export function initialTheme(): ThemePreference {
  return preferredTheme();
}

/**
 * Applies the theme to the document root: toggles the `radome-light` / `dark`
 * classes used by `index.css`, mirrors it into `data-theme`, and keeps native
 * controls / scrollbars in sync via `color-scheme`.
 */
export function applyThemeToDocument(
  theme: ThemePreference,
  root: HTMLElement | null = typeof document !== "undefined"
    ? document.documentElement
    : null,
): void {
  if (!root) {
    return;
  }
  root.classList.toggle("radome-light", theme === "light");
  root.classList.toggle("dark", theme === "dark");
  root.style.colorScheme = theme;
  root.dataset.theme = theme;
}

export function nextTheme(theme: ThemePreference): ThemePreference {
  return theme === "dark" ? "light" : "dark";
}

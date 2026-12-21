import { describe, expect, it } from "vitest";
import { detectInitialLocale, en, ja, translate, type TranslationKey } from "./i18n";

const nonTestSources = import.meta.glob<string>(
  ["../**/*.ts", "../**/*.tsx", "!../**/*.test.ts", "!../**/*.test.tsx", "!./i18n.ts"],
  { query: "?raw", import: "default", eager: true },
);

function extractPlaceholders(template: string): string[] {
  const matches = template.match(/\{([a-zA-Z0-9_]+)\}/g) ?? [];
  return [...new Set(matches)].sort();
}

describe("i18n dictionaries and locale detection", () => {
  it("maintains 100% key parity between en and ja with non-empty values", () => {
    const enKeys = Object.keys(en).sort();
    const jaKeys = Object.keys(ja).sort();
    expect(jaKeys).toEqual(enKeys);
    expect(enKeys.length).toBeGreaterThan(100);

    for (const key of enKeys as TranslationKey[]) {
      expect(en[key].trim().length, `en["${key}"] must not be empty`).toBeGreaterThan(0);
      expect(ja[key].trim().length, `ja["${key}"] must not be empty`).toBeGreaterThan(0);
    }
  });

  it("keeps interpolation placeholders consistent between en and ja and replaces them cleanly", () => {
    for (const key of Object.keys(en) as TranslationKey[]) {
      const enVars = extractPlaceholders(en[key]);
      const jaVars = extractPlaceholders(ja[key]);
      expect(jaVars, `placeholder mismatch on key "${key}"`).toEqual(enVars);

      if (enVars.length > 0) {
        const params: Record<string, string> = {};
        for (const token of enVars) {
          const name = token.slice(1, -1);
          params[name] = `VAL_${name}`;
        }
        const renderedEn = translate("en", key, params);
        const renderedJa = translate("ja", key, params);
        expect(renderedEn, `unreplaced placeholder in en["${key}"]`).not.toMatch(
          /\{[a-zA-Z0-9_]+\}/,
        );
        expect(renderedJa, `unreplaced placeholder in ja["${key}"]`).not.toMatch(
          /\{[a-zA-Z0-9_]+\}/,
        );
      }
    }
  });

  it("detects Japanese locales and defaults all others to English", () => {
    expect(detectInitialLocale({ language: "ja" })).toBe("ja");
    expect(detectInitialLocale({ language: "ja-JP" })).toBe("ja");
    expect(detectInitialLocale({ language: "JA-jp" })).toBe("ja");
    expect(detectInitialLocale({ language: "en-US" })).toBe("en");
    expect(detectInitialLocale({ language: "en" })).toBe("en");
    expect(detectInitialLocale({ language: "fr-FR" })).toBe("en");
    expect(detectInitialLocale({ language: "" })).toBe("en");
    expect(detectInitialLocale(null)).toBe("en");
  });

  it("ensures every i18n key in en/ja is referenced in non-test source files (0 unused keys)", () => {
    const combined = Object.values(nonTestSources).join("\n");
    const unused = (Object.keys(en) as TranslationKey[]).filter(
      (key) => !combined.includes(`"${key}"`) && !combined.includes(`'${key}'`),
    );
    expect(unused, `Unused i18n keys found: ${unused.join(", ")}`).toEqual([]);
  });
});

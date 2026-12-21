#!/usr/bin/env node
/**
 * Commercial-Safe npm License Gate for Radome (`apps/desktop`)
 *
 * Zero-dependency Node 22 ESM script that:
 *   1. Parses `apps/desktop/pnpm-lock.yaml` (with `package.json` fallback) to
 *      separate runtime production dependencies from build/test devDependencies.
 *   2. Scans every installed package in `apps/desktop/node_modules` (handling
 *      pnpm's `.pnpm` store, symlinks, and standard flat/nested layouts).
 *   3. Evaluates every SPDX license expression (`OR`, `AND`, parentheses, legacy
 *      `/` separators, and `{ type }` / `licenses[]` metadata) against a strict
 *      commercial-safe allowlist.
 *   4. Fails immediately (exit 1) on ANY strong copyleft, source-available,
 *      non-commercial, missing, or unknown license (GPL, AGPL, LGPL, SSPL,
 *      BUSL, CC-BY-NC, CC-BY-SA, CC-BY-ND, UNLICENSED, etc.).
 *   5. Prints a clean summary grouped by runtime vs devDependencies and calls
 *      out any weak-copyleft (`MPL-2.0`) or attribution-only data (`CC-BY-4.0`)
 *      packages for visibility.
 */

import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const REPO_ROOT = path.resolve(__dirname, "..");
const DESKTOP_DIR = path.join(REPO_ROOT, "apps", "desktop");
const NODE_MODULES_LINK = path.join(DESKTOP_DIR, "node_modules");
const LOCKFILE_PATH = path.join(DESKTOP_DIR, "pnpm-lock.yaml");
const PKG_JSON_PATH = path.join(DESKTOP_DIR, "package.json");

/**
 * Strictly commercial-safe permissive SPDX identifiers allowed everywhere
 * (both runtime production bundles and dev/build/test tooling).
 */
const PERMISSIVE_ALLOWLIST = new Set([
  "MIT",
  "MIT-0",
  "Apache-2.0",
  "BSD-2-Clause",
  "BSD-3-Clause",
  "ISC",
  "Zlib",
  "CC0-1.0",
  "0BSD",
  "Unlicense",
  "Python-2.0",
  "BlueOak-1.0.0",
]);

/**
 * Weak file-level copyleft / attribution-only licenses that are safe for
 * commercial use when unmodified and properly attributed in
 * THIRD_PARTY_NOTICES.md.
 *
 * NOTE: CC-BY-4.0 (attribution-only data license, e.g. `caniuse-lite`) is
 * restricted to devDependencies only; any CC-BY-NC / CC-BY-SA / CC-BY-ND
 * variant is unconditionally rejected.
 */
const WEAK_COPYLEFT_ALLOWED = new Set(["MPL-2.0"]);
const DEV_ONLY_ATTRIBUTION_ALLOWED = new Set(["CC-BY-4.0"]);

/**
 * Patterns that are unconditionally blocked whenever required by an SPDX
 * expression (i.e. not bypassed by a permissive `OR` branch).
 */
const FORBIDDEN_PATTERNS = [
  /\bA?GPL/i,
  /\bLGPL/i,
  /\bSSPL/i,
  /\bBUSL/i,
  /\bBSL\b/i, // Business Source License shorthand (Boost is BSL-1.0; not allowed in npm)
  /\bCPAL/i,
  /\bEUPL/i,
  /\bOSL/i,
  /\bCC-BY-NC/i,
  /\bCC-BY-ND/i,
  /\bCC-BY-SA/i,
  /\bUNLICENSED\b/i,
  /SEE LICENSE IN/i,
  /\bWTFPL\b/i,
];

function stripQuotes(s) {
  const t = s.trim();
  if ((t.startsWith("'") && t.endsWith("'")) || (t.startsWith('"') && t.endsWith('"'))) {
    return t.slice(1, -1);
  }
  return t;
}

function stripPeers(snapshotKey) {
  const idx = snapshotKey.indexOf("(");
  return idx === -1 ? snapshotKey : snapshotKey.slice(0, idx);
}

/**
 * Parse `pnpm-lock.yaml` (v9 format) to trace transitive production runtime
 * packages vs devDependencies.
 */
function parsePnpmLockfile(lockPath) {
  if (!fs.existsSync(lockPath)) {
    return { prodKeys: new Set(), devKeys: new Set(), directProd: new Set(), directDev: new Set() };
  }

  const lines = fs.readFileSync(lockPath, "utf8").split(/\r?\n/);
  let section = null;
  let importerSub = null;
  const directProdSnapshots = new Map();
  const directDevSnapshots = new Map();
  const snapshots = new Map();
  let curSnap = null;
  let snapSub = null;

  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];

    if (/^[a-zA-Z0-9_-]+:$/.test(line)) {
      section = line.slice(0, -1);
      importerSub = null;
      curSnap = null;
      snapSub = null;
      continue;
    }

    if (section === "importers") {
      if (/^    (dependencies|devDependencies|optionalDependencies):$/.test(line)) {
        importerSub = line.trim().slice(0, -1);
        continue;
      }
      if (importerSub && /^      ([^:]+):$/.test(line)) {
        const name = stripQuotes(line.trim().slice(0, -1));
        for (let j = i + 1; j < Math.min(i + 6, lines.length); j++) {
          const m = lines[j].match(/^        version:\s+(.+)$/);
          if (m) {
            const ver = stripQuotes(m[1]);
            const key = `${name}@${ver}`;
            if (importerSub === "devDependencies") {
              directDevSnapshots.set(name, key);
            } else {
              directProdSnapshots.set(name, key);
            }
            break;
          }
        }
      }
    } else if (section === "snapshots") {
      const mSnap = line.match(/^  ([^ ].+):(\s*\{\})?$/);
      if (mSnap && !line.startsWith("    ")) {
        curSnap = stripQuotes(mSnap[1]);
        snapshots.set(curSnap, new Set());
        snapSub = null;
        continue;
      }
      if (curSnap && /^    (dependencies|optionalDependencies):$/.test(line)) {
        snapSub = line.trim().slice(0, -1);
        continue;
      }
      if (curSnap && /^    [a-zA-Z]/.test(line)) {
        snapSub = null;
        continue;
      }
      if (curSnap && snapSub) {
        const mDep = line.match(/^      ([^:]+):\s*(.+)$/);
        if (mDep) {
          const depName = stripQuotes(mDep[1]);
          const depVer = stripQuotes(mDep[2]);
          const depKey =
            depVer.includes("@") && !/^\d/.test(depVer) ? depVer : `${depName}@${depVer}`;
          snapshots.get(curSnap).add(depKey);
        }
      }
    }
  }

  function collectReachable(startKeys) {
    const visited = new Set();
    const stack = [...startKeys];
    while (stack.length > 0) {
      const key = stack.pop();
      if (visited.has(key)) continue;
      visited.add(key);
      const deps = snapshots.get(key);
      if (deps) {
        for (const dep of deps) {
          if (!visited.has(dep)) stack.push(dep);
        }
      }
    }
    return new Set([...visited].map(stripPeers));
  }

  return {
    prodKeys: collectReachable(directProdSnapshots.values()),
    devKeys: collectReachable(directDevSnapshots.values()),
    directProd: new Set(directProdSnapshots.keys()),
    directDev: new Set(directDevSnapshots.keys()),
  };
}

/**
 * Extract normalized license string from package.json metadata.
 */
function extractLicense(pkg) {
  if (typeof pkg.license === "string" && pkg.license.trim().length > 0) {
    return pkg.license.trim();
  }
  if (pkg.license && typeof pkg.license === "object" && typeof pkg.license.type === "string") {
    return pkg.license.type.trim();
  }
  if (Array.isArray(pkg.licenses) && pkg.licenses.length > 0) {
    const parts = pkg.licenses
      .map((entry) => (typeof entry === "string" ? entry : entry?.type))
      .filter(Boolean);
    if (parts.length > 0) {
      return `(${parts.join(" OR ")})`;
    }
  }
  return null;
}

/**
 * Scan all installed packages under `apps/desktop/node_modules`.
 */
function scanInstalledPackages(nodeModulesPath) {
  if (!fs.existsSync(nodeModulesPath)) {
    throw new Error(
      `node_modules not found at ${nodeModulesPath}. Run 'pnpm -C apps/desktop install --frozen-lockfile' first.`,
    );
  }

  const realRoot = fs.realpathSync(nodeModulesPath);
  const packages = new Map();

  function inspectPackageDir(pkgDir) {
    const pkgJsonFile = path.join(pkgDir, "package.json");
    if (!fs.existsSync(pkgJsonFile)) return;
    let pkg;
    try {
      pkg = JSON.parse(fs.readFileSync(pkgJsonFile, "utf8"));
    } catch (err) {
      throw new Error(`Failed to parse ${pkgJsonFile}: ${err.message}`);
    }
    if (!pkg.name || !pkg.version) return;
    const key = `${pkg.name}@${pkg.version}`;
    if (!packages.has(key)) {
      packages.set(key, {
        key,
        name: pkg.name,
        version: pkg.version,
        license: extractLicense(pkg),
        path: pkgDir,
      });
    }
  }

  function scanNodeModulesDir(nmDir) {
    if (!fs.existsSync(nmDir)) return;
    for (const entry of fs.readdirSync(nmDir, { withFileTypes: true })) {
      if (entry.name === ".pnpm" || entry.name === ".bin" || entry.name.startsWith(".")) {
        continue;
      }
      const fullPath = path.join(nmDir, entry.name);
      if (entry.name.startsWith("@")) {
        if (fs.existsSync(fullPath)) {
          for (const sub of fs.readdirSync(fullPath, { withFileTypes: true })) {
            if (!sub.name.startsWith(".")) {
              inspectPackageDir(path.join(fullPath, sub.name));
            }
          }
        }
      } else {
        inspectPackageDir(fullPath);
      }
    }
  }

  // 1. Walk pnpm virtual store (captures every transitive package cleanly)
  const pnpmStore = path.join(realRoot, ".pnpm");
  if (fs.existsSync(pnpmStore)) {
    for (const entry of fs.readdirSync(pnpmStore, { withFileTypes: true })) {
      if (!entry.isDirectory() || entry.name === "node_modules") continue;
      scanNodeModulesDir(path.join(pnpmStore, entry.name, "node_modules"));
    }
  }

  // 2. Walk top-level node_modules as well (covers hoisted/non-pnpm layouts)
  scanNodeModulesDir(realRoot);

  return packages;
}

/**
 * Recursive-descent SPDX expression evaluator.
 * Supports `( ... )`, `OR`, `AND`, and legacy `/` (treated as `OR` per npm
 * conventions). Evaluates whether the expression is satisfied under the
 * commercial-safe allowlist for the given scope (`prod` vs `dev`).
 */
function tokenizeSpdx(expr) {
  const normalized = expr.trim().replace(/\s*\/\s*/g, " OR ");
  const tokens = [];
  let i = 0;
  while (i < normalized.length) {
    const ch = normalized[i];
    if (/\s/.test(ch)) {
      i++;
      continue;
    }
    if (ch === "(" || ch === ")") {
      tokens.push({ type: ch, value: ch });
      i++;
      continue;
    }
    let start = i;
    while (i < normalized.length && !/[\s()]/.test(normalized[i])) {
      i++;
    }
    const word = normalized.slice(start, i);
    if (word === "OR" || word === "AND") {
      tokens.push({ type: word, value: word });
    } else if (word === "WITH" && tokens.length > 0 && tokens[tokens.length - 1].type === "ID") {
      // Combine `<license> WITH <exception>` into a single license ID token
      while (i < normalized.length && /\s/.test(normalized[i])) i++;
      const excStart = i;
      while (i < normalized.length && !/[\s()]/.test(normalized[i])) i++;
      const exc = normalized.slice(excStart, i);
      tokens[tokens.length - 1].value += ` WITH ${exc}`;
    } else {
      tokens.push({ type: "ID", value: word });
    }
  }
  return tokens;
}

function evaluateLicenseId(id, isProd) {
  for (const rx of FORBIDDEN_PATTERNS) {
    if (rx.test(id)) {
      return { ok: false, matched: [], notices: [], rejected: [id] };
    }
  }
  if (PERMISSIVE_ALLOWLIST.has(id)) {
    return { ok: true, matched: [id], notices: [], rejected: [] };
  }
  if (WEAK_COPYLEFT_ALLOWED.has(id)) {
    return { ok: true, matched: [id], notices: [`weak-copyleft:${id}`], rejected: [] };
  }
  if (!isProd && DEV_ONLY_ATTRIBUTION_ALLOWED.has(id)) {
    return { ok: true, matched: [id], notices: [`dev-attribution:${id}`], rejected: [] };
  }
  return { ok: false, matched: [], notices: [], rejected: [id] };
}

function evaluateSpdxExpression(expr, isProd) {
  if (!expr || typeof expr !== "string") {
    return { ok: false, matched: [], notices: [], rejected: ["<MISSING>"] };
  }
  // Catch multi-word phrases like "SEE LICENSE IN LICENSE.md" before tokenizing
  for (const rx of FORBIDDEN_PATTERNS) {
    if (rx.test(expr) && !/\bOR\b/.test(expr)) {
      return { ok: false, matched: [], notices: [], rejected: [expr] };
    }
  }

  const tokens = tokenizeSpdx(expr);
  if (tokens.length === 0) {
    return { ok: false, matched: [], notices: [], rejected: ["<EMPTY>"] };
  }

  let pos = 0;

  function parseOr() {
    let left = parseAnd();
    while (pos < tokens.length && tokens[pos].type === "OR") {
      pos++;
      const right = parseAnd();
      if (left.ok && right.ok) {
        // Prefer purely permissive branch with fewer notices if both are ok
        left = left.notices.length <= right.notices.length ? left : right;
      } else if (left.ok) {
        // Choose left permissive branch
      } else if (right.ok) {
        left = right;
      } else {
        left = {
          ok: false,
          matched: [],
          notices: [],
          rejected: [...left.rejected, ...right.rejected],
        };
      }
    }
    return left;
  }

  function parseAnd() {
    let left = parsePrimary();
    while (pos < tokens.length && tokens[pos].type === "AND") {
      pos++;
      const right = parsePrimary();
      left = {
        ok: left.ok && right.ok,
        matched: [...left.matched, ...right.matched],
        notices: [...left.notices, ...right.notices],
        rejected: [...left.rejected, ...right.rejected],
      };
    }
    return left;
  }

  function parsePrimary() {
    if (pos >= tokens.length) {
      return { ok: false, matched: [], notices: [], rejected: ["<UNEXPECTED_END>"] };
    }
    const tok = tokens[pos];
    if (tok.type === "(") {
      pos++;
      const inner = parseOr();
      if (pos < tokens.length && tokens[pos].type === ")") {
        pos++;
      } else {
        return { ok: false, matched: [], notices: [], rejected: ["<UNCLOSED_PAREN>"] };
      }
      return inner;
    }
    if (tok.type === "ID") {
      pos++;
      return evaluateLicenseId(tok.value, isProd);
    }
    pos++;
    return { ok: false, matched: [], notices: [], rejected: [tok.value] };
  }

  const result = parseOr();
  if (pos !== tokens.length) {
    return {
      ok: false,
      matched: [],
      notices: [],
      rejected: [`<INVALID_SPDX:${expr}>`],
    };
  }
  return result;
}

function main() {
  const pkgJson = JSON.parse(fs.readFileSync(PKG_JSON_PATH, "utf8"));
  const lockInfo = parsePnpmLockfile(LOCKFILE_PATH);
  const directProdFallback = new Set(Object.keys(pkgJson.dependencies || {}));
  const packages = scanInstalledPackages(NODE_MODULES_LINK);

  const prodRows = [];
  const devRows = [];
  const violations = [];
  const weakCopyleftNotices = [];
  const devAttributionNotices = [];

  for (const pkg of [...packages.values()].sort((a, b) => a.key.localeCompare(b.key))) {
    const isProd =
      lockInfo.prodKeys.size > 0
        ? lockInfo.prodKeys.has(pkg.key)
        : directProdFallback.has(pkg.name);

    const evalResult = evaluateSpdxExpression(pkg.license, isProd);
    const row = { ...pkg, scope: isProd ? "prod" : "dev", evalResult };

    if (isProd) prodRows.push(row);
    else devRows.push(row);

    if (!evalResult.ok) {
      violations.push(row);
    } else {
      for (const n of evalResult.notices) {
        if (n.startsWith("weak-copyleft:")) {
          weakCopyleftNotices.push(row);
        } else if (n.startsWith("dev-attribution:")) {
          devAttributionNotices.push(row);
        }
      }
    }
  }

  function summarize(rows) {
    const counts = new Map();
    for (const r of rows) {
      const lic = r.license || "<MISSING>";
      counts.set(lic, (counts.get(lic) || 0) + 1);
    }
    return [...counts.entries()].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]));
  }

  console.log("=== Radome Frontend Commercial License Audit (`apps/desktop`) ===");
  console.log(
    `Scanned ${packages.size} unique installed npm packages (${prodRows.length} runtime/prod, ${devRows.length} dev-only).`,
  );

  console.log("\nRuntime (production) dependency licenses:");
  for (const [lic, count] of summarize(prodRows)) {
    console.log(`  ${String(count).padStart(4)}  ${lic}`);
  }

  console.log("\nDev / build / test dependency licenses:");
  for (const [lic, count] of summarize(devRows)) {
    console.log(`  ${String(count).padStart(4)}  ${lic}`);
  }

  if (weakCopyleftNotices.length > 0) {
    console.log("\nWeak file-level copyleft notices (commercial-safe when unmodified & attributed):");
    for (const r of weakCopyleftNotices) {
      console.log(`  [${r.scope}] ${r.key} -> ${r.license}`);
    }
  }

  if (devAttributionNotices.length > 0) {
    console.log("\nDev-only attribution data licenses (not shipped in runtime bundle):");
    for (const r of devAttributionNotices) {
      console.log(`  [${r.scope}] ${r.key} -> ${r.license}`);
    }
  }

  if (violations.length > 0) {
    console.error(`\nFAIL: ${violations.length} package(s) violated commercial-safe license policy:`);
    for (const v of violations) {
      console.error(
        `  - [${v.scope}] ${v.key}: license=${JSON.stringify(v.license)} (rejected: ${v.evalResult.rejected.join(", ")})`,
      );
    }
    process.exit(1);
  }

  console.log(
    "\nPASS: All runtime and dev npm dependencies satisfy Radome's commercial-safe SPDX license allowlist.",
  );
}

main();

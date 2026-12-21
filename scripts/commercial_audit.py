#!/usr/bin/env python3
"""Radome commercial-readiness audit (Python 3.11+ standard library only).

Usage:
    python3 scripts/commercial_audit.py --generate [--cargo PATH] [--pnpm PATH]
    python3 scripts/commercial_audit.py --check    [--cargo PATH] [--pnpm PATH]
    python3 scripts/commercial_audit.py --self-test

--generate
    Resolve the dependency graphs (``cargo metadata --locked`` for the root
    workspace and ``apps/desktop/src-tauri/Cargo.toml``; production npm
    dependencies via ``pnpm licenses list --prod --json`` with a
    ``pnpm list`` fallback) and write a deterministic
    ``THIRD_PARTY_LICENSES.md`` (sorted, no timestamps, no absolute local
    paths).

--check (default)
    Recompute the expected ``THIRD_PARTY_LICENSES.md`` and verify it matches,
    then validate license policy, required legal files/content, Cargo/npm/Tauri
    metadata consistency, wording/branding rules, and demo-secret isolation.
    Exits 0 only when every fatal check passes.

Policy summary
    * Permissive licenses only (see ALLOWED_LICENSES), plus MPL-2.0 for
      unmodified dependencies.
    * SPDX expression evaluation: OR = any allowed branch, AND = all allowed,
      WITH = allowed combination, legacy "/" = OR.
    * Any expression containing a prohibited license token is rejected, even
      inside OR, except for the single reviewed (package, expression) pair for
      ``r-efi`` (``MIT OR Apache-2.0 OR LGPL-2.1-or-later``), where Radome
      elects MIT/Apache-2.0 and never uses the LGPL option.
    * Missing/unlicensed/unknown license expressions are rejected.

This script performs no network access itself. It does not write secrets or
absolute user paths into the generated file.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import tomllib
from collections import Counter
from pathlib import Path
from typing import Any

# ---------------------------------------------------------------------------
# Constants
# ---------------------------------------------------------------------------

SCRIPT_DIR = Path(__file__).resolve().parent
DEFAULT_ROOT = SCRIPT_DIR.parent

GENERATED_RELPATH = "THIRD_PARTY_LICENSES.md"
EXPECTED_LICENSE = "Apache-2.0 OR MIT"
AUTHOR = "y-mitsuyoshi"
COPYRIGHT_LINE = "Copyright (c) 2026 y-mitsuyoshi"
REPO_URL = "https://github.com/y-mitsuyoshi/radome"
WORKSPACE_DESCRIPTION = "Radome \u2014 local-first cross-platform API client"
PROJECT_NAME = "Radome"

TAURI_MANIFEST = "apps/desktop/src-tauri/Cargo.toml"
TAURI_CONF = "apps/desktop/src-tauri/tauri.conf.json"
TAURI_ICON_SVG = "apps/desktop/src-tauri/icons/radome-icon.svg"
PACKAGE_JSON = "apps/desktop/package.json"
DESKTOP_DIR = "apps/desktop"
DEMO_SERVER_SOURCE = "crates/radome-server/src/lib.rs"

# Allowlist kept in sync with deny.toml. Anything not listed is denied.
ALLOWED_LICENSES = frozenset(
    {
        "MIT",
        "Apache-2.0",
        "Apache-2.0 WITH LLVM-exception",
        "BSD-2-Clause",
        "BSD-3-Clause",
        "ISC",
        "Unicode-3.0",
        "Unicode-DFS-2016",
        "Zlib",
        "MPL-2.0",
        "BSL-1.0",
        "CC0-1.0",
        "Unlicense",
        "0BSD",
        "CDLA-Permissive-2.0",
        "OpenSSL",
    }
)

# Prohibited license families (matched against the raw expression text).
PROHIBITED_LICENSE_PATTERNS = (
    r"\bA?GPL-\d",
    r"\bLGPL-\d",
    r"\bSSPL-\d",
    r"\bEUPL-\d",
    r"\bBUSL-\d",
    r"\bElastic-\d",
    r"\bCC-BY-(?:SA|NC)\b",
    r"\bOSL-\d",
    r"\bCPAL-\d",
    r"\bCDDL-\d",
    r"\bEPL-\d",
    r"\bQPL-\d",
    r"\bSleepycat\b",
    r"\bCommons-Clause\b",
    r"\bPolyForm-",
    r"\bUNLICENSED\b",
    r"\bNOASSERTION\b",
)

# The ONLY reviewed exception: a permissive OR-choice expression that offers
# MIT/Apache-2.0 alongside LGPL-2.1-or-later. Radome elects MIT/Apache-2.0 and
# does not use the LGPL alternative. Exact (package name, expression) match.
REVIEWED_LICENSE_EXCEPTIONS = {
    ("r-efi", "MIT OR Apache-2.0 OR LGPL-2.1-or-later"): (
        "Reviewed OR-choice exception: Radome elects the MIT or Apache-2.0 "
        "alternative and does not use the LGPL-2.1-or-later option"
    ),
}

REQUIRED_FILES = (
    "LICENSE-MIT",
    "LICENSE-APACHE",
    "NOTICE",
    "PRIVACY.md",
    "SECURITY.md",
    "docs/LEGAL_COMPLIANCE.md",
    "docs/COMMERCIAL_READINESS.md",
    "docs/DEPENDENCY_POLICY.md",
    GENERATED_RELPATH,
)

# Expected tauri.conf.json bundle values (R3 applies these in tauri.conf.json).
TAURI_BUNDLE_EXPECTED = {
    "publisher": AUTHOR,
    "copyright": COPYRIGHT_LINE,
    "category": "DeveloperTool",
    "shortDescription": "Local-first API client and protocol workbench",
    "longDescription": (
        "Radome is a local-first, Git-friendly API client and protocol "
        "workbench supporting HTTP, GraphQL, gRPC, WebSocket, SSE, and MCP "
        "with encrypted secrets and team sharing."
    ),
}

# Required content substrings (case-insensitive) for legal/compliance docs.
CONTENT_ASSERTIONS: dict[str, tuple[str, ...]] = {
    "LICENSE-MIT": (
        "MIT License",
        "Copyright (c) 2026 y-mitsuyoshi",
        "Permission is hereby granted, free of charge",
        'THE SOFTWARE IS PROVIDED "AS IS"',
    ),
    "LICENSE-APACHE": (
        "Apache License",
        "Version 2.0, January 2004",
        "http://www.apache.org/licenses/",
        "APPENDIX",
        "Copyright (c) 2026 y-mitsuyoshi",
    ),
    "NOTICE": (
        "Copyright (c) 2026 y-mitsuyoshi",
        "Apache-2.0 OR MIT",
        "All third-party trademarks are the property of their respective owners",
        "not affiliated with",
        "Kong",
        "Insomnia",
        "Postman",
        "Bruno",
        "OpenAI",
        "Anthropic",
        "Google",
        "Ollama",
        "RFC 4231",
        "RFC 7636",
        "AWS Signature Version 4",
        "THIRD_PARTY_LICENSES.md",
        "Trademark clearance",
        "external",
        "AS IS",
    ),
    "PRIVACY.md": (
        "local-first",
        "telemetry",
        "localStorage",
        "IndexedDB",
        "BYOK",
        "Argon2id",
        "XChaCha20-Poly1305",
        "Security Advisories",
    ),
    "SECURITY.md": (
        "Reporting a vulnerability",
        "Security Advisories",
        "security/advisories/new",
        "0.1.x",
        "Argon2id",
        "XChaCha20-Poly1305",
        "zero telemetry",
    ),
    "docs/LEGAL_COMPLIANCE.md": (
        "Not legal advice",
        "Copyright (c) 2026 y-mitsuyoshi",
        "not affiliated with",
        "RFC 4231",
        "RFC 7636",
        "AWS Signature Version 4",
        "trademark",
        "clearance",
        "external",
        "MPL-2.0",
        "r-efi",
        "LGPL-2.1-or-later",
        "cargo-deny 0.22",
        "export control",
    ),
    "docs/COMMERCIAL_READINESS.md": (
        "Copyright (c) 2026 y-mitsuyoshi",
        "code signing",
        "notarization",
        "legal review",
        "trademark",
        "publisher",
        "DeveloperTool",
        "shortDescription",
        "longDescription",
        "external",
    ),
    "docs/DEPENDENCY_POLICY.md": (
        "cargo deny",
        "lockfile",
        "advisories",
        "permissive",
        "MPL-2.0",
        "r-efi",
        "MIT OR Apache-2.0 OR LGPL-2.1-or-later",
        "cargo-deny 0.22",
        "dev-dependencies",
        "prost",
        "@codemirror/language",
    ),
    GENERATED_RELPATH: (
        "## Test vectors and publicly documented examples",
        "RFC 4231",
        "RFC 7636",
        "AWS Signature Version 4",
        "## Rust workspace",
        "## Tauri desktop",
        "## npm production dependencies",
        "## License texts and notices",
    ),
}

# Disallowed wording (absolute comparison / affiliation claims).
# Note: "Insomnia 互換" as a product-level claim is prohibited, while factual
# technical compatibility statements such as "`insomnia.*` / `pm.*` 互換"
# (script API namespace compatibility) are allowed; hence the separate
# adjacency-anchored pattern for 互換.
BANNED_WORDING_PATTERNS = (
    ("insomnia-absolute-claim", re.compile(r"insomnia[^\n]{0,20}(?:replacement|代替|が持つ)", re.IGNORECASE)),
    ("insomnia-compatible-claim", re.compile(r"insomnia(?:\s|　){0,3}互換", re.IGNORECASE)),
    ("replaces-insomnia", re.compile(r"replaces?(?:\s|　){0,3}insomnia", re.IGNORECASE)),
    ("postman-absolute-claim", re.compile(r"postman[^\n]{0,20}(?:replacement|代替)", re.IGNORECASE)),
    ("bruno-absolute-claim", re.compile(r"bruno[^\n]{0,20}(?:replacement|代替)", re.IGNORECASE)),
)

BRAND_FILE_PATTERN = re.compile(r"insomnia|postman|bruno|openai|anthropic|gemini|ollama|swagger|kong", re.IGNORECASE)
EXTERNAL_ASSET_URL_PATTERN = re.compile(
    r"https?://[^\s\"'<>)]+\.(?:png|jpe?g|gif|svg|webp|ico|bmp|avif|woff2?|ttf|otf|eot)(?:[?#][^\s\"'<>)]*)?",
    re.IGNORECASE,
)
FONT_URL_PATTERN = re.compile(r"url\(\s*[\"']?https?://", re.IGNORECASE)
COPYRIGHT_MARKER_PATTERN = re.compile(r"Copyright\s*\(c\)|SPDX-License-Identifier|Licensed under", re.IGNORECASE)
ALLOWED_COPYRIGHT_LINE_MARKERS = ("RFC 4231", "RFC 7636", "AWS Signature", "IETF")

LICENSE_FILE_PREFIXES = ("license", "licence", "copying", "copyright", "notice", "unlicense")
MAX_LICENSE_FILE_BYTES = 512 * 1024
TEXT_SCAN_MAX_BYTES = 4 * 1024 * 1024
TEXT_SCAN_SKIP_SUFFIXES = {
    ".png", ".jpg", ".jpeg", ".gif", ".ico", ".icns", ".wasm", ".pdf", ".zip",
    ".gz", ".br", ".woff", ".woff2", ".ttf", ".otf", ".sqlite", ".db", ".bin",
}
WALK_SKIP_DIRS = {".git", "target", "node_modules", ".agents", ".agent"}


class AuditError(Exception):
    """Raised when audit inputs cannot be collected."""


# ---------------------------------------------------------------------------
# Generic helpers
# ---------------------------------------------------------------------------

def sanitize(text: str, root: Path) -> str:
    """Replace absolute local paths with placeholders for log-safe output."""
    out = str(text)
    try:
        out = out.replace(str(root.resolve()), "<repo>")
    except OSError:
        out = out.replace(str(root), "<repo>")
    home = str(Path.home())
    if home and home != "/":
        out = out.replace(home, "$HOME")
    return out


def _read_text(path: Path) -> str | None:
    try:
        return path.read_text(encoding="utf-8")
    except (OSError, UnicodeDecodeError):
        return None


def _read_json(path: Path) -> Any:
    with open(path, encoding="utf-8") as fh:
        return json.load(fh)


def build_subprocess_env() -> dict[str, str]:
    """Prepare PATH for cargo/pnpm (WSL: ~/.cargo/bin, ~/.local/bin, newest nvm node)."""
    env = os.environ.copy()
    home = Path.home()
    extras: list[str] = []
    nvm = home / ".nvm" / "versions" / "node"
    if nvm.is_dir():
        candidates = sorted(
            (p for p in nvm.iterdir() if (p / "bin" / "node").is_file()),
            key=lambda p: p.name,
        )
        if candidates:
            extras.append(str(candidates[-1] / "bin"))
    for cand in (home / ".cargo" / "bin", home / ".local" / "bin"):
        if cand.is_dir():
            extras.append(str(cand))
    env["PATH"] = os.pathsep.join(extras + [env.get("PATH", "")])
    return env


def resolve_tool(explicit: str | None, name: str, fallback: Path) -> str:
    if explicit:
        return explicit
    found = shutil.which(name)
    if found:
        return found
    if fallback.is_file():
        return str(fallback)
    raise AuditError(f"required tool not found: {name} (use --{name} PATH)")


def run_cmd(cmd: list[str], cwd: Path, env: dict[str, str], timeout: int = 600) -> subprocess.CompletedProcess[str]:
    try:
        return subprocess.run(
            cmd,
            cwd=str(cwd),
            env=env,
            capture_output=True,
            text=True,
            timeout=timeout,
            check=False,
        )
    except FileNotFoundError as exc:
        raise AuditError(f"command not found: {cmd[0]} ({exc})") from exc
    except subprocess.TimeoutExpired as exc:
        raise AuditError(f"command timed out after {timeout}s: {cmd[0]} {cmd[1] if len(cmd) > 1 else ''}") from exc


# ---------------------------------------------------------------------------
# SPDX expression evaluation
# ---------------------------------------------------------------------------

class _ExprParser:
    def __init__(self, tokens: list[str]) -> None:
        self.tokens = tokens
        self.pos = 0

    def peek(self) -> str | None:
        return self.tokens[self.pos] if self.pos < len(self.tokens) else None

    def take(self) -> str | None:
        tok = self.peek()
        self.pos += 1
        return tok

    def parse(self) -> tuple[Any, ...]:
        node = self.parse_or()
        if self.peek() is not None:
            raise ValueError(f"unexpected token {self.peek()!r}")
        return node

    def parse_or(self) -> tuple[Any, ...]:
        node = self.parse_and()
        while self.peek() == "OR":
            self.take()
            node = ("or", node, self.parse_and())
        return node

    def parse_and(self) -> tuple[Any, ...]:
        node = self.parse_with()
        while self.peek() == "AND":
            self.take()
            node = ("and", node, self.parse_with())
        return node

    def parse_with(self) -> tuple[Any, ...]:
        node = self.parse_atom()
        if self.peek() == "WITH":
            self.take()
            exc = self.take()
            if exc is None or exc in ("(", ")", "AND", "OR", "WITH"):
                raise ValueError("invalid WITH exception")
            node = ("with", node, exc)
        return node

    def parse_atom(self) -> tuple[Any, ...]:
        tok = self.take()
        if tok == "(":
            node = self.parse_or()
            if self.take() != ")":
                raise ValueError("unclosed parenthesis")
            return node
        if tok is None or tok in ("(", ")", "AND", "OR", "WITH"):
            raise ValueError("expected license identifier")
        return ("lic", tok)


def _tokenize_spdx(expr: str) -> list[str]:
    tokens: list[str] = []
    i = 0
    s = expr.strip()
    while i < len(s):
        ch = s[i]
        if ch.isspace():
            i += 1
            continue
        if ch in "()":
            tokens.append(ch)
            i += 1
            continue
        j = i
        while j < len(s) and not s[j].isspace() and s[j] not in "()":
            j += 1
        tokens.append(s[i:j])
        i = j
    return tokens


def _eval_node(node: tuple[Any, ...]) -> bool:
    kind = node[0]
    if kind == "lic":
        return node[1] in ALLOWED_LICENSES
    if kind == "with":
        inner = node[1]
        if inner[0] != "lic":
            raise ValueError("invalid WITH expression")
        return f"{inner[1]} WITH {node[2]}" in ALLOWED_LICENSES
    if kind == "or":
        return _eval_node(node[1]) or _eval_node(node[2])
    if kind == "and":
        return _eval_node(node[1]) and _eval_node(node[2])
    raise ValueError("invalid expression node")


def _contains_prohibited_token(expr: str) -> list[str]:
    # SPDX identifiers are case-insensitive; match prohibited tokens regardless of case
    # so expressions like "MIT OR gpl-3.0-only" are rejected even under OR.
    hits = []
    for pat in PROHIBITED_LICENSE_PATTERNS:
        if re.search(pat, expr, re.IGNORECASE):
            hits.append(pat)
    return hits


def evaluate_license_expression(expr: str | None, package_name: str | None = None) -> tuple[bool, str]:
    """Evaluate an SPDX license expression against Radome's license policy.

    Returns (allowed, reason). Prohibited license tokens always fail unless the
    exact (package_name, expression) pair is in REVIEWED_LICENSE_EXCEPTIONS.
    """
    raw = (expr or "").strip()
    if not raw:
        return False, "missing/unlicensed license expression"

    # Legacy slash dual-license shorthand (e.g. "MIT/Apache-2.0", "Apache-2.0 / MIT")
    normalized = re.sub(r"\s*/\s*", " OR ", raw)
    hits = _contains_prohibited_token(raw)
    if hits:
        exception = REVIEWED_LICENSE_EXCEPTIONS.get((package_name or "", raw))
        if exception is None:
            return False, f"contains prohibited license token(s): {raw!r}"
        try:
            ok = _eval_node(_ExprParser(_tokenize_spdx(normalized)).parse())
        except ValueError as exc:
            return False, f"invalid SPDX expression {raw!r}: {exc}"
        if not ok:
            return False, f"reviewed exception does not satisfy allowlist: {raw!r}"
        return True, f"allowed ({exception})"

    try:
        ok = _eval_node(_ExprParser(_tokenize_spdx(normalized)).parse())
    except ValueError as exc:
        return False, f"invalid SPDX expression {raw!r}: {exc}"
    if not ok:
        return False, f"license expression not satisfied by allowlist: {raw!r}"
    return True, "allowed"


def evaluate_packages(packages: list[dict[str, Any]]) -> list[tuple[str, str, str]]:
    violations: list[tuple[str, str, str]] = []
    for pkg in packages:
        ok, reason = evaluate_license_expression(pkg.get("license"), pkg.get("name"))
        if not ok:
            violations.append((pkg.get("key", "?"), pkg.get("license") or "", reason))
    return violations


def find_banned_wording_in_text(text: str) -> list[tuple[str, str]]:
    """Return [(pattern-name, line-excerpt)] for disallowed wording in text."""
    hits: list[tuple[str, str]] = []
    for line_no, line in enumerate(text.splitlines(), start=1):
        for name, rx in BANNED_WORDING_PATTERNS:
            if rx.search(line):
                hits.append((name, f"line {line_no}: {line.strip()[:120]}"))
    return hits


# ---------------------------------------------------------------------------
# Dependency data collection
# ---------------------------------------------------------------------------

def _cargo_metadata(cargo: str, root: Path, manifest_rel: str, env: dict[str, str]) -> dict[str, Any]:
    cp = run_cmd(
        [cargo, "metadata", "--locked", "--format-version", "1", "--manifest-path", manifest_rel],
        cwd=root,
        env=env,
    )
    if cp.returncode != 0:
        lines = (cp.stderr or cp.stdout or "").strip().splitlines()
        detail_text = sanitize(lines[-1], root) if lines else ""
        raise AuditError(f"cargo metadata --locked failed for {manifest_rel} (exit {cp.returncode}): {detail_text}")
    try:
        return json.loads(cp.stdout)
    except ValueError as exc:
        raise AuditError(f"cargo metadata output for {manifest_rel} was not valid JSON: {exc}") from exc


def _collect_rust_packages(meta: dict[str, Any], repo_root: Path) -> list[dict[str, Any]]:
    members = set(meta.get("workspace_members") or [])
    resolved_root = repo_root.resolve()
    records: dict[tuple[str, str], dict[str, Any]] = {}
    for p in meta.get("packages") or []:
        if p.get("id") in members:
            continue
        name = str(p.get("name") or "")
        manifest_path = Path(str(p.get("manifest_path") or ""))
        try:
            inside = manifest_path.resolve().is_relative_to(resolved_root)
        except OSError:
            inside = False
        if name.startswith("radome-") and inside:
            continue
        version = str(p.get("version") or "")
        license_str = str(p.get("license") or "").strip()
        repo = str(p.get("repository") or p.get("homepage") or "").strip()
        if not repo:
            repo = f"https://crates.io/crates/{name}"
        records[(name, version)] = {
            "name": name,
            "version": version,
            "license": license_str,
            "repository": repo,
            "source_dir": manifest_path.parent if manifest_path.name else None,
            "ecosystem": "rust",
            "key": f"{name}@{version}",
        }
    return sorted(records.values(), key=lambda pkg: (pkg["name"], pkg["version"]))


def _normalize_repository(value: Any) -> str:
    if isinstance(value, dict):
        value = value.get("url") or ""
    if not value:
        return ""
    v = str(value).strip()
    if v.startswith("git+"):
        v = v[4:]
    if v.startswith("github:"):
        v = "https://github.com/" + v[len("github:"):]
    elif v.startswith("git@github.com:"):
        v = "https://github.com/" + v[len("git@github.com:"):]
    elif v.startswith("ssh://git@github.com/"):
        v = "https://github.com/" + v[len("ssh://git@github.com/"):]
    elif v.startswith("git://github.com/"):
        v = "https://github.com/" + v[len("git://github.com/"):]
    v = v.split("#", 1)[0]
    if v.endswith(".git"):
        v = v[:-4]
    return v.strip()


def _npm_record_from(path: Path, name: str, version: str, fallback_license: str, fallback_homepage: str) -> dict[str, Any]:
    pkg_json: dict[str, Any] = {}
    pj_path = path / "package.json"
    try:
        loaded = _read_json(pj_path)
        if isinstance(loaded, dict):
            pkg_json = loaded
    except (OSError, ValueError):
        pkg_json = {}
    license_str = fallback_license
    pj_license = pkg_json.get("license")
    if isinstance(pj_license, str) and pj_license.strip():
        license_str = pj_license.strip()
    repo = _normalize_repository(pkg_json.get("repository"))
    if not repo:
        repo = str(pkg_json.get("homepage") or fallback_homepage or "").strip()
    if not repo:
        repo = f"https://www.npmjs.com/package/{name}"
    return {
        "name": name,
        "version": version,
        "license": license_str.strip(),
        "repository": repo,
        "source_dir": path,
        "ecosystem": "npm",
        "key": f"{name}@{version}",
    }


def _collect_npm_via_licenses(pnpm: str, desktop_dir: Path, env: dict[str, str]) -> list[dict[str, Any]]:
    cp = run_cmd([pnpm, "licenses", "list", "--prod", "--json"], cwd=desktop_dir, env=env)
    if cp.returncode != 0:
        raise AuditError(f"pnpm licenses list --prod --json failed (exit {cp.returncode})")
    try:
        data = json.loads(cp.stdout)
    except ValueError as exc:
        raise AuditError(f"pnpm licenses JSON could not be parsed: {exc}") from exc
    if not isinstance(data, dict) or not data:
        raise AuditError("pnpm licenses list returned no data")

    records: dict[tuple[str, str], dict[str, Any]] = {}
    for lic_key, entries in data.items():
        if not isinstance(entries, list):
            continue
        for entry in entries:
            if not isinstance(entry, dict):
                continue
            name = entry.get("name")
            if not name:
                continue
            fallback_license = entry.get("license")
            if not isinstance(fallback_license, str) or not fallback_license.strip():
                fallback_license = lic_key if isinstance(lic_key, str) else ""
            fallback_homepage = str(entry.get("homepage") or "")
            dirs_by_version: dict[str, Path] = {}
            for raw_path in entry.get("paths") or []:
                p = Path(str(raw_path))
                try:
                    pj = _read_json(p / "package.json")
                except (OSError, ValueError):
                    continue
                ver = str(pj.get("version") or "") if isinstance(pj, dict) else ""
                if ver:
                    dirs_by_version[ver] = p
            versions = [str(v) for v in (entry.get("versions") or [])]
            if not versions and dirs_by_version:
                versions = sorted(dirs_by_version)
            for ver in versions:
                key = (str(name), ver)
                if key in records:
                    continue
                src = dirs_by_version.get(ver)
                if src is None:
                    records[key] = {
                        "name": str(name),
                        "version": ver,
                        "license": fallback_license.strip(),
                        "repository": fallback_homepage or f"https://www.npmjs.com/package/{name}",
                        "source_dir": None,
                        "ecosystem": "npm",
                        "key": f"{name}@{ver}",
                    }
                else:
                    records[key] = _npm_record_from(src, str(name), ver, fallback_license, fallback_homepage)
    if not records:
        raise AuditError("no production npm packages were resolved from pnpm licenses output")
    return sorted(records.values(), key=lambda pkg: (pkg["name"], pkg["version"]))


def _collect_npm_via_list(pnpm: str, desktop_dir: Path, env: dict[str, str]) -> list[dict[str, Any]]:
    cp = run_cmd([pnpm, "list", "--prod", "--depth", "Infinity", "--json"], cwd=desktop_dir, env=env)
    if cp.returncode != 0:
        raise AuditError(f"pnpm list --prod --json failed (exit {cp.returncode})")
    try:
        data = json.loads(cp.stdout)
    except ValueError as exc:
        raise AuditError(f"pnpm list JSON could not be parsed: {exc}") from exc

    found: dict[tuple[str, str], Path] = {}

    def visit(deps: Any) -> None:
        if not isinstance(deps, dict):
            return
        for name, node in deps.items():
            if not isinstance(node, dict):
                continue
            version = node.get("version")
            raw_path = node.get("path")
            if version and raw_path:
                found[(str(name), str(version))] = Path(str(raw_path))
            visit(node.get("dependencies"))

    if isinstance(data, list):
        for project in data:
            if isinstance(project, dict):
                visit(project.get("dependencies"))
    if not found:
        raise AuditError("no production npm packages were resolved from pnpm list output")

    records: list[dict[str, Any]] = []
    for (name, version), path in sorted(found.items()):
        records.append(_npm_record_from(path, name, version, "", ""))
    return records


def collect_npm_packages(pnpm: str, root: Path, env: dict[str, str]) -> list[dict[str, Any]]:
    desktop_dir = root / DESKTOP_DIR
    errors: list[str] = []
    try:
        return _collect_npm_via_licenses(pnpm, desktop_dir, env)
    except AuditError as exc:
        errors.append(str(exc))
    try:
        return _collect_npm_via_list(pnpm, desktop_dir, env)
    except AuditError as exc:
        errors.append(str(exc))
    raise AuditError("unable to collect npm production dependencies: " + "; ".join(errors))


def collect_data(cargo: str, pnpm: str, root: Path, env: dict[str, str]) -> dict[str, Any]:
    root_meta = _cargo_metadata(cargo, root, "Cargo.toml", env)
    tauri_meta = _cargo_metadata(cargo, root, TAURI_MANIFEST, env)
    root_pkgs = _collect_rust_packages(root_meta, root)
    tauri_pkgs = _collect_rust_packages(tauri_meta, root)
    npm_pkgs = collect_npm_packages(pnpm, root, env)
    return {
        "root_meta": root_meta,
        "tauri_meta": tauri_meta,
        "root_pkgs": root_pkgs,
        "tauri_pkgs": tauri_pkgs,
        "npm_pkgs": npm_pkgs,
    }


# ---------------------------------------------------------------------------
# License texts and THIRD_PARTY_LICENSES.md generation
# ---------------------------------------------------------------------------

def _license_files(source_dir: Path | None) -> list[Path]:
    if source_dir is None:
        return []
    try:
        if not source_dir.is_dir():
            return []
        entries = sorted(source_dir.iterdir(), key=lambda p: p.name.lower())
    except OSError:
        return []
    out: list[Path] = []
    for p in entries:
        try:
            if p.is_file() and p.name.lower().startswith(LICENSE_FILE_PREFIXES):
                out.append(p)
        except OSError:
            continue
    return out


def _read_normalized_text(path: Path) -> str | None:
    try:
        raw = path.read_bytes()
    except OSError:
        return None
    if len(raw) > MAX_LICENSE_FILE_BYTES:
        return None
    text = raw.decode("utf-8", errors="replace").replace("\r\n", "\n").replace("\r", "\n")
    return text.rstrip() + "\n"


def collect_license_texts(
    packages: list[dict[str, Any]],
) -> tuple[list[tuple[str, dict[str, Any]]], list[tuple[str, str, str]]]:
    """Extract and deduplicate license texts from local package sources."""
    texts: dict[str, dict[str, Any]] = {}
    missing: list[tuple[str, str, str]] = []
    for pkg in packages:
        found = False
        for f in _license_files(pkg.get("source_dir")):
            normalized = _read_normalized_text(f)
            if not normalized:
                continue
            found = True
            digest = hashlib.sha256(normalized.encode("utf-8")).hexdigest()
            rec = texts.setdefault(digest, {"text": normalized, "files": set(), "packages": set()})
            rec["files"].add(f.name)
            rec["packages"].add(pkg["key"])
        if not found:
            missing.append((pkg["name"], pkg["version"], pkg.get("license") or ""))
    for rec in texts.values():
        rec["files"] = sorted(rec["files"])
        rec["packages"] = sorted(rec["packages"])
    ordered = sorted(
        texts.items(),
        key=lambda kv: (min(kv[1]["packages"]), kv[1]["files"][0] if kv[1]["files"] else "", kv[0]),
    )
    return ordered, sorted(set(missing))


def _cell(value: str) -> str:
    return str(value).replace("\\", "\\\\").replace("|", "\\|").replace("\n", " ")


def _license_counts(packages: list[dict[str, Any]]) -> list[tuple[str, int]]:
    counts = Counter((p.get("license") or "(none)") for p in packages)
    return sorted(counts.items(), key=lambda kv: (-kv[1], kv[0]))


def _table_counts_lines(packages: list[dict[str, Any]]) -> list[str]:
    lines = ["| License expression | Packages |", "| --- | ---: |"]
    for lic, count in _license_counts(packages):
        lines.append(f"| `{_cell(lic)}` | {count} |")
    return lines


def _table_packages_lines(packages: list[dict[str, Any]]) -> list[str]:
    lines = ["| Package | Version | License | Repository / Source |", "| --- | --- | --- | --- |"]
    for p in packages:
        lines.append(
            f"| `{_cell(p['name'])}` | {_cell(p['version'])} | `{_cell(p.get('license') or '(none)')}` | {_cell(p['repository'])} |"
        )
    return lines


def _fence_for(text: str) -> str:
    longest = max((len(m) for m in re.findall(r"`+", text)), default=0)
    return "`" * max(3, longest + 1)


def _render_text_entries(texts: list[tuple[str, dict[str, Any]]], heading_level: int) -> list[str]:
    if not texts:
        return ["(no license texts were extracted)"]
    lines: list[str] = []
    hashes = "#" * heading_level
    for idx, (_digest, rec) in enumerate(texts, start=1):
        fence = _fence_for(rec["text"])
        files = ", ".join(f"`{f}`" for f in rec["files"])
        lines.append(f"{hashes} License text {idx} ({len(rec['packages'])} package(s); file(s): {files})")
        lines.append("")
        lines.append("Packages: " + ", ".join(f"`{k}`" for k in rec["packages"]))
        lines.append("")
        lines.append(f"{fence}text")
        lines.append(rec["text"].rstrip("\n"))
        lines.append(fence)
        lines.append("")
    return lines


def _render_missing_table(missing: list[tuple[str, str, str]]) -> list[str]:
    lines = [
        "| Package | Version | Declared license |",
        "| --- | --- | --- |",
    ]
    for name, version, lic in sorted(missing):
        lines.append(f"| `{_cell(name)}` | {_cell(version)} | `{_cell(lic or '(none)')}` |")
    return lines


def _section_summary(name: str, packages: list[dict[str, Any]]) -> str:
    distinct = len({p.get("license") or "" for p in packages})
    prohibited = len(evaluate_packages(packages))
    return f"| {name} | {len(packages)} | {distinct} | {prohibited} |"


def build_third_party_licenses(
    root_pkgs: list[dict[str, Any]],
    tauri_pkgs: list[dict[str, Any]],
    npm_pkgs: list[dict[str, Any]],
) -> str:
    rust_union_map: dict[tuple[str, str], dict[str, Any]] = {}
    for pkg in root_pkgs + tauri_pkgs:
        rust_union_map[(pkg["name"], pkg["version"])] = pkg
    rust_union = sorted(rust_union_map.values(), key=lambda p: (p["name"], p["version"]))
    rust_texts, rust_missing = collect_license_texts(rust_union)
    npm_texts, npm_missing = collect_license_texts(npm_pkgs)

    mpl_names = sorted(
        {
            p["name"]
            for p in rust_union + npm_pkgs
            if "MPL-2.0" in (p.get("license") or "")
        }
    )

    lines: list[str] = [
        "# Third-Party Licenses",
        "",
        "<!-- GENERATED FILE - DO NOT EDIT MANUALLY. Regenerate with `python3 scripts/commercial_audit.py --generate`; verify with `python3 scripts/commercial_audit.py --check`. -->",
        "",
        f"{PROJECT_NAME} is licensed under `{EXPECTED_LICENSE}` ({COPYRIGHT_LINE}).",
        "This file inventories the third-party open-source components resolved for",
        f"{PROJECT_NAME} and is generated from actual dependency metadata. Output is",
        "deterministic (sorted, no timestamps, no absolute local paths).",
        "",
        "- Sources: `Cargo.lock` (Rust workspace), `apps/desktop/src-tauri/Cargo.lock`",
        "  (Tauri desktop crate), and production dependencies from",
        "  `apps/desktop/pnpm-lock.yaml` (devDependencies are excluded).",
        "- Policy: permissive licenses only, plus MPL-2.0 for unmodified dependencies.",
        "  GPL/AGPL/SSPL/LGPL/EUPL/BUSL/Elastic/CC-BY-SA/CC-BY-NC and unlicensed code",
        "  are prohibited. See `deny.toml`, `docs/LEGAL_COMPLIANCE.md`, and",
        "  `docs/DEPENDENCY_POLICY.md`.",
        "",
        "## Summary",
        "",
        "| Ecosystem | Packages | Distinct licenses | Prohibited |",
        "| --- | ---: | ---: | ---: |",
        _section_summary("Rust workspace (`Cargo.lock`)", root_pkgs),
        _section_summary("Tauri desktop (`apps/desktop/src-tauri/Cargo.lock`)", tauri_pkgs),
        _section_summary("npm production (`apps/desktop/pnpm-lock.yaml`)", npm_pkgs),
        "",
        "### Policy notes",
        "",
        "- License policy: permissive licenses only, plus MPL-2.0 for unmodified",
        "  dependencies. GPL/AGPL/SSPL/LGPL/EUPL/BUSL/Elastic/CC-BY-SA/CC-BY-NC and",
        "  unlicensed code are prohibited.",
        f"- MPL-2.0 weak-copyleft crates used unmodified: {', '.join(f'`{n}`' for n in mpl_names) if mpl_names else '(none in current lockfiles)'}.",
        "- Reviewed expression exception: `r-efi` declares",
        "  `MIT OR Apache-2.0 OR LGPL-2.1-or-later`. Radome elects the MIT or",
        "  Apache-2.0 alternative and does not use the LGPL-2.1-or-later option. This",
        "  exact (package, expression) pair is the only reviewed exception; any other",
        "  expression containing a prohibited license token fails the audit.",
        "- `dunce` declares `CC0-1.0 OR MIT-0 OR Apache-2.0`; it passes via the allowed",
        "  CC0-1.0 / Apache-2.0 alternatives (`MIT-0` is not on the allowlist).",
        "- First-party `radome-*` crates in this repository are excluded.",
        "",
        "## Rust workspace (`Cargo.lock`)",
        "",
        f"{len(root_pkgs)} external packages (first-party `radome-*` workspace crates excluded).",
        "",
        "### License counts",
        "",
        *_table_counts_lines(root_pkgs),
        "",
        "### Packages",
        "",
        *_table_packages_lines(root_pkgs),
        "",
        "## Tauri desktop (`apps/desktop/src-tauri/Cargo.lock`)",
        "",
        f"{len(tauri_pkgs)} external packages (first-party `radome-*` path crates and the",
        "`radome-desktop` workspace member itself are excluded).",
        "",
        "### License counts",
        "",
        *_table_counts_lines(tauri_pkgs),
        "",
        "### Packages",
        "",
        *_table_packages_lines(tauri_pkgs),
        "",
        "## npm production dependencies (`apps/desktop/pnpm-lock.yaml`)",
        "",
        f"{len(npm_pkgs)} production packages (devDependencies are excluded).",
        "",
        "### License counts",
        "",
        *_table_counts_lines(npm_pkgs),
        "",
        "### Packages",
        "",
        *_table_packages_lines(npm_pkgs),
        "",
        "## Test vectors and publicly documented examples",
        "",
        "Radome's tests use the following public test vectors and publicly documented",
        "example values. They are attributed in `NOTICE` and",
        "`docs/LEGAL_COMPLIANCE.md` and are included for interoperability testing only",
        "(they are not real credentials and are not copied implementation code):",
        "",
        "- **RFC 4231 Test Case 2** (HMAC-SHA-256, key `Jefe`, data",
        "  `what do ya want for nothing?`) - IETF RFC 4231, IETF Trust documents.",
        "  Used in `crates/radome-crypto/src/lib.rs` and",
        "  `crates/radome-core/src/template.rs` tests.",
        "- **RFC 7636 Appendix B** (PKCE S256 test vector) - IETF RFC 7636, IETF Trust",
        "  documents. Used in `crates/radome-auth/src/lib.rs` tests.",
        "- **AWS Signature Version 4 public documentation example values** (example",
        "  access key ID `AKIAIOSFODNN7EXAMPLE` and example secret access key",
        "  `wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY`) - Amazon Web Services public",
        "  documentation examples; documented placeholders, not real credentials.",
        "  Used in `crates/radome-auth/src/lib.rs` and `crates/radome-ai/src/lib.rs`",
        "  tests.",
        "",
        "## License texts and notices",
        "",
        "The license texts and notices below are extracted from the local package",
        "sources (Cargo registry cache and installed `node_modules`) for the packages",
        "listed above. Texts are deduplicated by normalized content; where one text is",
        "shared by multiple packages, all packages are listed. Packages that declare a",
        "license but ship no license file are listed at the end of this section; the",
        "SPDX declaration in the tables above applies and the upstream repository",
        "should be consulted for the full text.",
        "",
        f"### Rust license texts ({len(rust_texts)} unique texts)",
        "",
        *_render_text_entries(rust_texts, 4),
        f"### npm license texts ({len(npm_texts)} unique texts)",
        "",
        *_render_text_entries(npm_texts, 4),
        "### Packages without a shipped license file",
        "",
        f"Rust packages without a license file in their local source: {len(rust_missing)}.",
        "",
        *_render_missing_table(rust_missing),
        "",
        f"npm packages without a license file in their local source: {len(npm_missing)}.",
        "",
        *_render_missing_table(npm_missing),
        "",
    ]
    return "\n".join(lines)


# ---------------------------------------------------------------------------
# Individual checks (pure-ish functions so they can be fixture-tested)
# ---------------------------------------------------------------------------

def check_required_files(root: Path) -> list[str]:
    errors = []
    for rel in REQUIRED_FILES:
        if not (root / rel).is_file():
            errors.append(f"required file missing: {rel}")
    return errors


def check_required_content(root: Path) -> tuple[list[tuple[bool, str]], list[str]]:
    results: list[tuple[bool, str]] = []
    errors: list[str] = []
    for rel, needles in CONTENT_ASSERTIONS.items():
        text = _read_text(root / rel)
        if text is None:
            # Missing file is reported by check_required_files; skip per-needle noise.
            continue
        lowered = text.lower()
        for needle in needles:
            ok = needle.lower() in lowered
            results.append((ok, f"{rel} contains {needle!r}"))
            if not ok:
                errors.append(f"{rel} is missing required content: {needle!r}")
    return results, errors


def check_workspace_cargo(root: Path) -> list[str]:
    errors: list[str] = []
    text = _read_text(root / "Cargo.toml")
    if text is None:
        return ["Cargo.toml is missing or unreadable"]
    try:
        doc = tomllib.loads(text)
    except tomllib.TOMLDecodeError as exc:
        return [f"Cargo.toml is not valid TOML: {exc}"]
    workspace = doc.get("workspace") if isinstance(doc.get("workspace"), dict) else {}
    wp = workspace.get("package") if isinstance(workspace.get("package"), dict) else {}
    expected = {
        "version": "0.1.0",
        "license": EXPECTED_LICENSE,
        "authors": [AUTHOR],
        "description": WORKSPACE_DESCRIPTION,
        "repository": REPO_URL,
        "publish": False,
    }
    for key, want in expected.items():
        if wp.get(key) != want:
            errors.append(f"Cargo.toml [workspace.package].{key} = {wp.get(key)!r}, expected {want!r}")
    homepage = wp.get("homepage")
    if homepage is not None and homepage != REPO_URL:
        errors.append("Cargo.toml [workspace.package].homepage has an unexpected value")
    members = workspace.get("members") if isinstance(workspace.get("members"), list) else []
    if len(members) != 12:
        errors.append(f"Cargo.toml [workspace].members should list 12 crates (got {len(members)})")
    exclude = workspace.get("exclude") if isinstance(workspace.get("exclude"), list) else []
    if "apps/desktop/src-tauri" not in exclude:
        errors.append("Cargo.toml [workspace].exclude should contain 'apps/desktop/src-tauri'")
    return errors


def check_crate_manifests(root: Path) -> list[str]:
    errors: list[str] = []
    manifests = sorted((root / "crates").glob("*/Cargo.toml"))
    if len(manifests) != 12:
        errors.append(f"expected 12 crate manifests under crates/*/Cargo.toml, found {len(manifests)}")
    fields = ("license", "authors", "description", "repository", "publish")
    for path in manifests:
        rel = path.relative_to(root).as_posix()
        text = _read_text(path)
        if text is None:
            errors.append(f"{rel} is missing or unreadable")
            continue
        try:
            doc = tomllib.loads(text)
        except tomllib.TOMLDecodeError as exc:
            errors.append(f"{rel} is not valid TOML: {exc}")
            continue
        package = doc.get("package") if isinstance(doc.get("package"), dict) else {}
        expected_name = path.parent.name
        if package.get("name") != expected_name:
            errors.append(f"{rel} package.name = {package.get('name')!r}, expected {expected_name!r}")
        for field in fields:
            if package.get(field) != {"workspace": True}:
                errors.append(f"{rel} [package].{field} should be {{ workspace = true }}")
    return errors


def check_tauri_manifest(root: Path) -> list[str]:
    errors: list[str] = []
    rel = TAURI_MANIFEST
    text = _read_text(root / rel)
    if text is None:
        return [f"{rel} is missing or unreadable"]
    try:
        doc = tomllib.loads(text)
    except tomllib.TOMLDecodeError as exc:
        return [f"{rel} is not valid TOML: {exc}"]
    package = doc.get("package") if isinstance(doc.get("package"), dict) else {}
    expected = {
        "name": "radome-desktop",
        "version": "0.1.0",
        "license": EXPECTED_LICENSE,
        "authors": [AUTHOR],
        "description": WORKSPACE_DESCRIPTION,
        "repository": REPO_URL,
        "publish": False,
    }
    for key, want in expected.items():
        if package.get(key) != want:
            errors.append(f"{rel} [package].{key} = {package.get(key)!r}, expected {want!r}")
    deps = doc.get("dependencies") if isinstance(doc.get("dependencies"), dict) else {}
    for unused in ("serde", "serde_json", "tokio"):
        if unused in deps:
            errors.append(f"{rel} still declares removed direct dependency {unused!r}")
    if "radome-server" in deps:
        errors.append(f"{rel} must not depend on the demo server crate 'radome-server'")
    return errors


def check_resolved_metadata(root_meta: dict[str, Any] | None, tauri_meta: dict[str, Any] | None) -> list[str]:
    errors: list[str] = []
    if not isinstance(root_meta, dict):
        return ["root cargo metadata unavailable for resolved metadata check"]
    members = set(root_meta.get("workspace_members") or [])
    root_members = [p for p in (root_meta.get("packages") or []) if p.get("id") in members]
    if len(root_members) != 12:
        errors.append(f"resolved root workspace has {len(root_members)} members, expected 12")
    for p in root_members:
        name = p.get("name")
        if p.get("license") != EXPECTED_LICENSE:
            errors.append(f"resolved package {name}: license={p.get('license')!r}, expected {EXPECTED_LICENSE!r}")
        if p.get("authors") != [AUTHOR]:
            errors.append(f"resolved package {name}: authors={p.get('authors')!r}, expected {[AUTHOR]!r}")
        if p.get("description") != WORKSPACE_DESCRIPTION:
            errors.append(f"resolved package {name}: description mismatch")
        if p.get("repository") != REPO_URL:
            errors.append(f"resolved package {name}: repository={p.get('repository')!r}")
        if p.get("publish") != []:
            errors.append(f"resolved package {name}: publish should resolve to [] (publish = false)")
    if isinstance(tauri_meta, dict):
        desktop = [p for p in (tauri_meta.get("packages") or []) if p.get("name") == "radome-desktop"]
        if len(desktop) != 1:
            errors.append("resolved Tauri metadata does not contain exactly one radome-desktop package")
        else:
            p = desktop[0]
            if p.get("license") != EXPECTED_LICENSE:
                errors.append(f"resolved radome-desktop: license={p.get('license')!r}")
            if p.get("authors") != [AUTHOR]:
                errors.append(f"resolved radome-desktop: authors={p.get('authors')!r}")
            if p.get("description") != WORKSPACE_DESCRIPTION:
                errors.append("resolved radome-desktop: description mismatch")
            if p.get("repository") != REPO_URL:
                errors.append(f"resolved radome-desktop: repository={p.get('repository')!r}")
            if p.get("publish") != []:
                errors.append("resolved radome-desktop: publish should resolve to [] (publish = false)")
        names = {p.get("name") for p in (tauri_meta.get("packages") or [])}
        if "radome-server" in names:
            errors.append("Tauri resolved dependency graph must not include radome-server (demo server)")
    else:
        errors.append("Tauri cargo metadata unavailable for resolved metadata check")
    return errors


def check_package_json(root: Path) -> list[str]:
    errors: list[str] = []
    path = root / PACKAGE_JSON
    try:
        data = _read_json(path)
    except (OSError, ValueError) as exc:
        return [f"{PACKAGE_JSON} is missing or invalid JSON: {exc}"]
    if not isinstance(data, dict):
        return [f"{PACKAGE_JSON} is not a JSON object"]
    expected = {
        "name": "radome-desktop",
        "private": True,
        "version": "0.1.0",
        "license": EXPECTED_LICENSE,
        "author": AUTHOR,
        "description": WORKSPACE_DESCRIPTION,
        "homepage": REPO_URL,
    }
    for key, want in expected.items():
        if data.get(key) != want:
            errors.append(f"{PACKAGE_JSON} {key} = {data.get(key)!r}, expected {want!r}")
    repo = data.get("repository")
    if repo != {"type": "git", "url": REPO_URL + ".git"}:
        errors.append(f"{PACKAGE_JSON} repository = {repo!r}, expected type=git and {REPO_URL + '.git'}")
    deps = data.get("dependencies") if isinstance(data.get("dependencies"), dict) else {}
    dev_deps = data.get("devDependencies") if isinstance(data.get("devDependencies"), dict) else {}
    if "@codemirror/language" in deps or "@codemirror/language" in dev_deps:
        errors.append(f"{PACKAGE_JSON} still lists the unused direct dependency @codemirror/language")
    if not deps:
        errors.append(f"{PACKAGE_JSON} dependencies are empty")
    scripts = data.get("scripts") if isinstance(data.get("scripts"), dict) else {}
    for script in ("dev", "build", "typecheck", "test", "check"):
        if script not in scripts:
            errors.append(f"{PACKAGE_JSON} is missing script {script!r}")
    return errors


def check_tauri_conf(root: Path) -> list[str]:
    errors: list[str] = []
    path = root / TAURI_CONF
    try:
        data = _read_json(path)
    except (OSError, ValueError) as exc:
        return [f"{TAURI_CONF} is missing or invalid JSON: {exc}"]
    if not isinstance(data, dict):
        return [f"{TAURI_CONF} is not a JSON object"]
    if data.get("productName") != PROJECT_NAME:
        errors.append(f"{TAURI_CONF} productName = {data.get('productName')!r}, expected {PROJECT_NAME!r}")
    if data.get("identifier") != "dev.radome.app":
        errors.append(f"{TAURI_CONF} identifier = {data.get('identifier')!r}, expected 'dev.radome.app'")
    bundle = data.get("bundle") if isinstance(data.get("bundle"), dict) else {}
    for key, want in TAURI_BUNDLE_EXPECTED.items():
        if bundle.get(key) != want:
            errors.append(f"{TAURI_CONF} bundle.{key} = {bundle.get(key)!r}, expected {want!r}")
    wins = data.get("app", {}).get("windows", []) if isinstance(data.get("app"), dict) else []
    if not isinstance(wins, list) or not wins or not isinstance(wins[0], dict):
        errors.append(f"{TAURI_CONF} app.windows[0] is missing")
    elif wins[0].get("dragDropEnabled") is not False:
        errors.append(f"{TAURI_CONF} app.windows[0].dragDropEnabled should be false")
    security = data.get("app", {}).get("security", {}) if isinstance(data.get("app"), dict) else {}
    if not isinstance(security, dict) or "default-src 'self'" not in str(security.get("csp") or ""):
        errors.append(f"{TAURI_CONF} app.security.csp is missing the 'self' default-src policy")
    return errors


def check_deny_toml(root: Path) -> list[str]:
    errors: list[str] = []
    text = _read_text(root / "deny.toml")
    if text is None:
        return ["deny.toml is missing or unreadable"]
    try:
        data = tomllib.loads(text)
    except tomllib.TOMLDecodeError as exc:
        return [f"deny.toml is not valid TOML: {exc}"]
    lowered = text.lower()
    licenses = data.get("licenses") if isinstance(data.get("licenses"), dict) else {}
    allow = licenses.get("allow") if isinstance(licenses.get("allow"), list) else []
    allow_set = {str(x) for x in allow}
    if allow_set != set(ALLOWED_LICENSES):
        missing = sorted(set(ALLOWED_LICENSES) - allow_set)
        extra = sorted(allow_set - set(ALLOWED_LICENSES))
        errors.append(f"deny.toml [licenses].allow does not match the documented policy (missing={missing}, extra={extra})")
    if len(allow) != len(allow_set):
        errors.append("deny.toml [licenses].allow contains duplicates")
    for entry in allow:
        if _contains_prohibited_token(str(entry)):
            errors.append(f"deny.toml [licenses].allow contains prohibited license: {entry!r}")
    # cargo-deny 0.22 removed these keys; the explicit allowlist is default-deny.
    for removed in ("deny", "unlicensed"):
        if removed in licenses:
            errors.append(
                f"deny.toml [licenses].{removed} is rejected by cargo-deny 0.22.3 "
                "(removed in PR #611; explicit allowlist is default-deny)"
            )
    advisories = data.get("advisories") if isinstance(data.get("advisories"), dict) else {}
    if advisories.get("yanked") != "deny":
        errors.append("deny.toml [advisories].yanked should be \"deny\"")
    if advisories.get("ignore") != []:
        errors.append("deny.toml [advisories].ignore should be []")
    bans = data.get("bans") if isinstance(data.get("bans"), dict) else {}
    if bans.get("multiple-versions") != "warn":
        errors.append("deny.toml [bans].multiple-versions should be \"warn\"")
    if bans.get("wildcards") != "warn":
        errors.append("deny.toml [bans].wildcards should be \"warn\"")
    sources = data.get("sources") if isinstance(data.get("sources"), dict) else {}
    if sources.get("unknown-registry") != "deny":
        errors.append("deny.toml [sources].unknown-registry should be \"deny\"")
    if sources.get("unknown-git") != "deny":
        errors.append("deny.toml [sources].unknown-git should be \"deny\"")
    # Documented prohibited families + schema note must be present.
    for token in ("GPL-2.0", "GPL-3.0", "AGPL-3.0", "LGPL-2.1", "LGPL-3.0", "SSPL-1.0", "EUPL-1.2", "BUSL-1.1", "CC-BY-SA", "CC-BY-NC"):
        if token.lower() not in lowered:
            errors.append(f"deny.toml should document prohibited license family {token!r}")
    if "cargo-deny 0.22" not in lowered or "removed" not in lowered:
        errors.append("deny.toml should document the cargo-deny 0.22 schema change (deny/unlicensed keys removed)")
    return errors


def check_wording(root: Path) -> tuple[list[tuple[bool, str]], list[str]]:
    results: list[tuple[bool, str]] = []
    errors: list[str] = []
    targets: list[Path] = []
    readme = root / "README.md"
    if readme.is_file():
        targets.append(readme)
    else:
        errors.append("README.md is missing")
    docs_dir = root / "docs"
    if docs_dir.is_dir():
        targets.extend(sorted(p for p in docs_dir.glob("*.md") if p.is_file()))
    src_dir = root / "apps" / "desktop" / "src"
    if src_dir.is_dir():
        for p in sorted(src_dir.rglob("*")):
            if p.is_file() and p.suffix.lower() in {".ts", ".tsx", ".js", ".jsx", ".css", ".html"}:
                targets.append(p)
    hits: list[str] = []
    for path in targets:
        text = _read_text(path)
        if text is None:
            continue
        rel = path.relative_to(root).as_posix()
        for name, detail in find_banned_wording_in_text(text):
            hits.append(f"{rel} [{name}] {detail}")
    results.append((not hits, "no prohibited absolute comparison wording in README.md/docs/UI source"))
    for hit in hits:
        errors.append(f"prohibited wording: {hit}")

    # Canonical non-affiliation disclaimer presence in README (NOTICE/LEGAL checked via content assertions).
    readme_text = _read_text(readme) if readme.is_file() else None
    ok = bool(readme_text and "not affiliated with" in readme_text.lower())
    results.append((ok, "README.md contains a non-affiliation disclaimer ('not affiliated with')"))
    if not ok:
        errors.append("README.md is missing a non-affiliation disclaimer ('not affiliated with')")
    return results, errors


def check_assets_and_fonts(root: Path) -> tuple[list[tuple[bool, str]], list[str]]:
    results: list[tuple[bool, str]] = []
    errors: list[str] = []
    icon = root / TAURI_ICON_SVG
    icon_text = _read_text(icon)
    ok = bool(icon_text and "<svg" in icon_text.lower())
    results.append((ok, f"{TAURI_ICON_SVG} exists and is a self-authored SVG"))
    if not ok:
        errors.append(f"{TAURI_ICON_SVG} is missing or not an SVG file")

    brand_files: list[str] = []
    for base_rel in ("apps/desktop/src", "apps/desktop/src-tauri/icons"):
        base = root / base_rel
        if not base.is_dir():
            continue
        for p in sorted(base.rglob("*")):
            if p.is_file() and BRAND_FILE_PATTERN.search(p.name):
                brand_files.append(p.relative_to(root).as_posix())
    ok = not brand_files
    results.append((ok, "no third-party brand-named asset files under apps/desktop/src or icons"))
    if not ok:
        errors.append("third-party brand-named asset files found: " + ", ".join(brand_files))

    font_hits: list[str] = []
    src_dir = root / "apps" / "desktop" / "src"
    if src_dir.is_dir():
        for p in sorted(src_dir.rglob("*")):
            if not (p.is_file() and p.suffix.lower() in {".ts", ".tsx", ".js", ".jsx", ".css", ".html"}):
                continue
            text = _read_text(p)
            if text is None:
                continue
            rel = p.relative_to(root).as_posix()
            is_test_file = ".test." in p.name.lower() or ".spec." in p.name.lower()
            for lineno, line in enumerate(text.splitlines(), start=1):
                low = line.lower()
                if "@font-face" in low or "fonts.googleapis.com" in low or "fonts.gstatic.com" in low or "use.typekit.net" in low:
                    font_hits.append(f"{rel}:{lineno}: external/bundled font reference")
                elif not is_test_file and (EXTERNAL_ASSET_URL_PATTERN.search(line) or FONT_URL_PATTERN.search(line)):
                    font_hits.append(f"{rel}:{lineno}: external font/image URL")
    ok = not font_hits
    results.append((ok, "no bundled/external web fonts or external image URLs in apps/desktop/src"))
    if not ok:
        errors.append("external font/image references found: " + "; ".join(font_hits))
    return results, errors


def check_copyright_provenance(root: Path) -> tuple[list[tuple[bool, str]], list[str]]:
    results: list[tuple[bool, str]] = []
    errors: list[str] = []
    files: list[Path] = []
    crates_dir = root / "crates"
    if crates_dir.is_dir():
        files.extend(sorted(p for p in crates_dir.rglob("*.rs") if p.is_file()))
    src_dir = root / "apps" / "desktop" / "src"
    if src_dir.is_dir():
        files.extend(sorted(p for p in src_dir.rglob("*") if p.is_file() and p.suffix.lower() in {".ts", ".tsx", ".css"}))
    tauri_src = root / "apps" / "desktop" / "src-tauri" / "src"
    if tauri_src.is_dir():
        files.extend(sorted(p for p in tauri_src.rglob("*.rs") if p.is_file()))
    hits: list[str] = []
    for p in files:
        text = _read_text(p)
        if text is None:
            continue
        for lineno, line in enumerate(text.splitlines(), start=1):
            if COPYRIGHT_MARKER_PATTERN.search(line):
                if any(marker.lower() in line.lower() for marker in ALLOWED_COPYRIGHT_LINE_MARKERS):
                    continue
                hits.append(f"{p.relative_to(root).as_posix()}:{lineno}")
    ok = not hits
    results.append((ok, "no third-party copyright/SPDX notices in project source"))
    if not ok:
        errors.append("third-party copyright/SPDX markers found in source: " + ", ".join(hits[:10]))
    return results, errors


def check_test_vector_attribution(root: Path) -> tuple[list[tuple[bool, str]], list[str]]:
    results: list[tuple[bool, str]] = []
    errors: list[str] = []
    detected: set[str] = set()
    crates_dir = root / "crates"
    if crates_dir.is_dir():
        for p in sorted(crates_dir.rglob("*.rs")):
            text = _read_text(p)
            if text is None:
                continue
            if "RFC 4231" in text or "what do ya want for nothing" in text:
                detected.add("RFC 4231")
            if "RFC 7636" in text:
                detected.add("RFC 7636")
            if "AKIAIOSFODNN7EXAMPLE" in text:
                detected.add("AWS Signature Version 4")
    expected = {"RFC 4231", "RFC 7636", "AWS Signature Version 4"}
    ok = expected.issubset(detected)
    results.append((ok, f"public test vectors detected in source ({', '.join(sorted(detected)) or 'none'})"))
    if not ok:
        errors.append("expected public test vectors were not detected in crates/**/*.rs: " + ", ".join(sorted(expected - detected)))
    # If detected, attribution must be present in NOTICE, LEGAL_COMPLIANCE and generated file.
    for rel in ("NOTICE", "docs/LEGAL_COMPLIANCE.md", GENERATED_RELPATH):
        text = _read_text(root / rel)
        lowered = (text or "").lower()
        missing = sorted(tok for tok in detected if tok.lower() not in lowered)
        ok = text is not None and not missing
        results.append((ok, f"{rel} attributes detected public test vectors"))
        if not ok:
            errors.append(f"{rel} is missing attribution for detected test vectors: {missing}")
    return results, errors


def _iter_repo_files(root: Path) -> list[Path]:
    out: list[Path] = []
    for dirpath, dirnames, filenames in os.walk(root):
        dirnames[:] = sorted(d for d in dirnames if d not in WALK_SKIP_DIRS)
        for fn in sorted(filenames):
            p = Path(dirpath) / fn
            if p.is_symlink():
                continue
            out.append(p)
    return out


def check_demo_secret_isolation(root: Path) -> tuple[list[tuple[bool, str]], list[str]]:
    results: list[tuple[bool, str]] = []
    errors: list[str] = []
    server_src = _read_text(root / DEMO_SERVER_SOURCE)
    if server_src is None:
        return [(False, f"{DEMO_SERVER_SOURCE} exists")], [f"{DEMO_SERVER_SOURCE} is missing"]
    match = re.search(r'DEMO_SEED_SECRET_VALUE\s*:\s*&str\s*=\s*"([^"]+)"', server_src)
    if not match:
        return [(False, "demo seed secret constant located in demo server")], [
            "could not locate DEMO_SEED_SECRET_VALUE in crates/radome-server/src/lib.rs"
        ]
    secret = match.group(1)
    ok = bool(secret) and secret.startswith("radome_demo_")
    results.append((ok, "demo seed secret constant is defined only in the demo server source"))
    if not ok:
        errors.append("demo seed secret constant has an unexpected value")
        return results, errors

    secret_bytes = secret.encode("utf-8")
    leaks: list[str] = []
    for p in _iter_repo_files(root):
        if p.suffix.lower() in TEXT_SCAN_SKIP_SUFFIXES:
            continue
        try:
            if p.stat().st_size > TEXT_SCAN_MAX_BYTES:
                continue
            data = p.read_bytes()
        except OSError:
            continue
        if secret_bytes in data:
            rel = p.relative_to(root).as_posix()
            if rel != DEMO_SERVER_SOURCE:
                leaks.append(rel)
    ok = not leaks
    results.append((ok, "demo seed secret value appears only in crates/radome-server/src/lib.rs"))
    if not ok:
        errors.append("demo seed secret leaked outside the demo server: " + ", ".join(leaks[:10]))

    tauri_src = root / "apps" / "desktop" / "src-tauri" / "src"
    startup_leaks: list[str] = []
    if tauri_src.is_dir():
        for p in sorted(tauri_src.rglob("*.rs")):
            text = _read_text(p)
            if text is None:
                continue
            if "DEMO_SEED_SECRET" in text or "seed_vault_secret_if_empty" in text or secret in text:
                startup_leaks.append(p.relative_to(root).as_posix())
    ok = not startup_leaks
    results.append((ok, "desktop startup path does not reference demo secret seeding"))
    if not ok:
        errors.append("demo secret seeding referenced in Tauri startup path: " + ", ".join(startup_leaks))
    return results, errors


# ---------------------------------------------------------------------------
# Self tests (policy + broken-fixture checks)
# ---------------------------------------------------------------------------

def run_self_tests() -> list[str]:
    failures: list[str] = []

    def expect_allowed(expr: str, pkg: str | None = None) -> None:
        ok, reason = evaluate_license_expression(expr, pkg)
        if not ok:
            failures.append(f"expected allowed: {expr!r} ({reason})")

    def expect_rejected(expr: str | None, pkg: str | None = None) -> None:
        ok, reason = evaluate_license_expression(expr, pkg)
        if ok:
            failures.append(f"expected rejected: {expr!r} ({reason})")

    for expr in (
        "MIT",
        "Apache-2.0",
        "BSD-2-Clause",
        "BSD-3-Clause",
        "ISC",
        "MIT OR Apache-2.0",
        "MIT/Apache-2.0",
        "Apache-2.0 / MIT",
        "Apache-2.0 WITH LLVM-exception",
        "Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT",
        "Unlicense OR MIT",
        "Unlicense/MIT",
        "CC0-1.0 OR MIT-0 OR Apache-2.0",
        "(MIT OR Apache-2.0) AND Unicode-3.0",
        "Apache-2.0 AND ISC",
        "MIT AND BSD-3-Clause",
        "Zlib OR Apache-2.0 OR MIT",
        "MPL-2.0",
    ):
        expect_allowed(expr)

    for expr in (
        "GPL-2.0-only",
        "GPL-2.0-or-later",
        "GPL-3.0-only",
        "GPL-3.0-or-later",
        "AGPL-3.0-only",
        "AGPL-3.0-or-later",
        "LGPL-2.1-only",
        "LGPL-2.1-or-later",
        "LGPL-3.0-only",
        "LGPL-3.0-or-later",
        "SSPL-1.0",
        "EUPL-1.2",
        "BUSL-1.1",
        "Elastic-2.0",
        "CC-BY-SA-4.0",
        "CC-BY-NC-4.0",
        "MIT OR GPL-3.0-only",
        "MIT AND GPL-3.0-only",
        "MIT AND Zlib OR GPL-3.0-only",
        "MIT OR LGPL-2.1-or-later",
        # Prohibited-token matching must be case-insensitive (mixed-case OR bypass).
        "MIT OR gpl-3.0-only",
        "MIT OR Gpl-3.0-only",
        "MIT OR gpl-3.0-or-later",
        "MIT OR agpl-3.0-only",
        "MIT OR lgpl-2.1-or-later",
        "MIT OR sspl-1.0",
        "MIT OR elastic-2.0",
        "MIT OR cc-by-sa-4.0",
        "MIT OR unlicensed",
        "",
        None,
        "UNLICENSED",
        "LicenseRef-Custom",
        "MIT OR",
        "(MIT",
        "BSD-4-Clause",
    ):
        expect_rejected(expr)

    expect_allowed("MIT OR Apache-2.0 OR LGPL-2.1-or-later", "r-efi")
    expect_rejected("MIT OR Apache-2.0 OR LGPL-2.1-or-later", "other-crate")
    expect_rejected("MIT OR Apache-2.0 OR LGPL-2.1-or-later")
    expect_rejected("MIT OR GPL-3.0-only", "r-efi")
    expect_rejected("MIT OR gpl-3.0-only", "r-efi")
    expect_rejected("MIT OR Apache-2.0 OR lgpl-2.1-or-later", "r-efi")

    # Wording scan helpers
    for bad in (
        "Insomnia 代替ツール",
        "Insomnia が持つ機能",
        "Insomnia 互換",
        "Insomnia replacement",
        "replaces Insomnia",
        "Postman replacement",
        "Bruno replacement",
    ):
        if not find_banned_wording_in_text(bad):
            failures.append(f"banned wording not detected: {bad!r}")
    for clean in (
        "Radome imports Insomnia and Postman collections.",
        "- **Pre/Post scripts**: `insomnia.*` / `pm.*` 互換 API on the QuickJS sandbox.",
    ):
        if find_banned_wording_in_text(clean):
            failures.append(f"clean compatibility wording was falsely flagged: {clean!r}")

    # Required files fixture
    with tempfile.TemporaryDirectory() as td:
        troot = Path(td)
        if len(check_required_files(troot)) < len(REQUIRED_FILES):
            failures.append("missing required files were not reported in fixture")
        for rel in REQUIRED_FILES:
            p = troot / rel
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_text("stub\n", encoding="utf-8", newline="\n")
        if check_required_files(troot):
            failures.append("required files fixture still reports errors")

    # Metadata/deny fixtures: intentionally broken files must fail.
    with tempfile.TemporaryDirectory() as td:
        troot = Path(td)
        (troot / "Cargo.toml").write_text(
            '[workspace]\nmembers = ["crates/only-one"]\nexclude = []\n[workspace.package]\nlicense = "MIT"\n',
            encoding="utf-8",
        )
        if not check_workspace_cargo(troot):
            failures.append("broken Cargo.toml fixture was not detected")
        (troot / "apps" / "desktop" / "src-tauri").mkdir(parents=True)
        (troot / PACKAGE_JSON).write_text('{"name": "radome-desktop"}\n', encoding="utf-8")
        if not check_package_json(troot):
            failures.append("broken package.json fixture was not detected")
        (troot / TAURI_CONF).write_text(
            '{"productName": "Radome", "identifier": "dev.radome.app", "bundle": {"publisher": "wrong"}}\n',
            encoding="utf-8",
        )
        if not check_tauri_conf(troot):
            failures.append("broken tauri.conf.json fixture was not detected")
        (troot / "deny.toml").write_text(
            '[licenses]\nallow = ["GPL-3.0-only"]\ndeny = ["MIT"]\nunlicensed = "deny"\n',
            encoding="utf-8",
        )
        if not check_deny_toml(troot):
            failures.append("broken deny.toml fixture was not detected")

    return failures


# ---------------------------------------------------------------------------
# Main audit execution
# ---------------------------------------------------------------------------

def compare_generated(existing_path: Path, expected_text: str) -> str | None:
    if not existing_path.is_file():
        return f"{GENERATED_RELPATH} is missing (run --generate)"
    try:
        existing = existing_path.read_text(encoding="utf-8")
    except (OSError, UnicodeDecodeError) as exc:
        return f"{GENERATED_RELPATH} cannot be read: {exc}"
    if existing == expected_text:
        return None
    e_lines = existing.splitlines()
    x_lines = expected_text.splitlines()
    for idx, (a, b) in enumerate(zip(e_lines, x_lines), start=1):
        if a != b:
            return f"{GENERATED_RELPATH} is out of date (first difference at line {idx}; run --generate)"
    return f"{GENERATED_RELPATH} is out of date (line count {len(e_lines)} != expected {len(x_lines)}; run --generate)"


def run_check(args: argparse.Namespace) -> int:
    root = Path(args.root).resolve()
    results: list[tuple[str, bool, str]] = []
    advisories: list[str] = []

    def record(status: str, ok: bool, message: str) -> None:
        results.append((status, ok, message))
        print(f"{status}: {message}")

    # 1. Self tests (policy + fixtures)
    self_failures = run_self_tests()
    record("PASS" if not self_failures else "FAIL", not self_failures, f"built-in self-tests ({len(self_failures)} failure(s))")
    for failure in self_failures:
        print(f"      self-test failure: {failure}")

    # 2. Collect dependency metadata
    env = build_subprocess_env()
    data: dict[str, Any] | None = None
    collection_error: str | None = None
    try:
        cargo = resolve_tool(args.cargo, "cargo", Path.home() / ".cargo" / "bin" / "cargo")
        pnpm = resolve_tool(args.pnpm, "pnpm", Path.home() / ".local" / "bin" / "pnpm")
        data = collect_data(cargo, pnpm, root, env)
    except AuditError as exc:
        collection_error = sanitize(str(exc), root)

    if data is None:
        record("FAIL", False, f"dependency collection failed: {collection_error}")
    else:
        root_pkgs = data["root_pkgs"]
        tauri_pkgs = data["tauri_pkgs"]
        npm_pkgs = data["npm_pkgs"]

        for label, pkgs in (
            ("Rust workspace (`Cargo.lock`)", root_pkgs),
            ("Tauri desktop (`apps/desktop/src-tauri/Cargo.lock`)", tauri_pkgs),
            ("npm production (`apps/desktop/pnpm-lock.yaml`)", npm_pkgs),
        ):
            ok = len(pkgs) > 0
            record("PASS" if ok else "FAIL", ok, f"{label}: {len(pkgs)} external package(s) resolved")

        for label, pkgs in (
            ("Rust workspace", root_pkgs),
            ("Tauri desktop", tauri_pkgs),
            ("npm production", npm_pkgs),
        ):
            violations = evaluate_packages(pkgs)
            ok = not violations
            record("PASS" if ok else "FAIL", ok, f"{label}: no prohibited/unknown/unlicensed licenses ({len(violations)} violation(s))")
            for key, lic, reason in violations[:20]:
                print(f"      license violation: {key}: {lic!r}: {reason}")

        # Reviewed exception transparency: confirm r-efi packages use the reviewed expression.
        r_efi = [p for p in (root_pkgs + tauri_pkgs) if p["name"] == "r-efi"]
        if r_efi:
            bad = [p for p in r_efi if p["license"] not in {expr for (_n, expr) in REVIEWED_LICENSE_EXCEPTIONS}]
            record(
                "PASS" if not bad else "FAIL",
                not bad,
                f"reviewed r-efi OR-choice exception applied to {len(r_efi)} resolved version(s)",
            )
            if bad:
                print("      unexpected r-efi license expression: " + ", ".join(f"{p['key']}={p['license']!r}" for p in bad))

        expected_text = build_third_party_licenses(root_pkgs, tauri_pkgs, npm_pkgs)
        drift = compare_generated(root / GENERATED_RELPATH, expected_text)
        record("PASS" if drift is None else "FAIL", drift is None, drift or f"{GENERATED_RELPATH} matches regenerated dependency data")
        data["expected_text"] = expected_text

    # 3. Required files + content
    missing = check_required_files(root)
    record("PASS" if not missing else "FAIL", not missing, "required legal/compliance files exist")
    for err in missing:
        print(f"      {err}")
    content_results, content_errors = check_required_content(root)
    for ok, message in content_results:
        record("PASS" if ok else "FAIL", ok, message)
    for err in content_errors:
        print(f"      {err}")

    # 4. Metadata checks
    metadata_checks: list[tuple[str, list[str]]] = [
        ("workspace Cargo.toml metadata", check_workspace_cargo(root)),
        ("crate Cargo.toml metadata inheritance", check_crate_manifests(root)),
        ("Tauri Cargo.toml metadata/dependencies", check_tauri_manifest(root)),
        ("apps/desktop/package.json metadata", check_package_json(root)),
        ("tauri.conf.json metadata", check_tauri_conf(root)),
        ("deny.toml policy configuration", check_deny_toml(root)),
        (
            "resolved Cargo metadata values",
            check_resolved_metadata(data["root_meta"] if data else None, data["tauri_meta"] if data else None),
        ),
    ]
    for label, errs in metadata_checks:
        ok = not errs
        record("PASS" if ok else "FAIL", ok, f"{label}: {'ok' if ok else 'FAILED'}")
        for err in errs:
            print(f"      {err}")

    # 5. Wording / branding / assets / provenance / test vectors / demo secret
    for label, fn in (
        ("wording scan", check_wording),
        ("assets/fonts scan", check_assets_and_fonts),
        ("copyright provenance scan", check_copyright_provenance),
        ("test vector attribution", check_test_vector_attribution),
        ("demo secret isolation", check_demo_secret_isolation),
    ):
        fn_results, fn_errors = fn(root)
        for ok, message in fn_results:
            record("PASS" if ok else "FAIL", ok, f"{label}: {message}")
        for err in fn_errors:
            print(f"      detail: {err}")

    # 6. Advisory (non-fatal): F3-owned UI disclaimer. F3 is implemented in
    # parallel; record presence/absence without failing C1's gate.
    ui_files = ("apps/desktop/src/components/ToolsDrawer.tsx", "apps/desktop/src/components/AiAssistantDrawer.tsx")
    missing_ui = []
    for rel in ui_files:
        text = _read_text(root / rel) or ""
        lowered = text.lower()
        if "third-party-trademark-disclaimer" not in text or "not affiliated" not in lowered:
            missing_ui.append(rel)
    if missing_ui:
        advisories.append(
            "UI disclaimer (data-testid=\"third-party-trademark-disclaimer\" + non-affiliation text) "
            "not yet present in: " + ", ".join(missing_ui) + " [F3-owned, pending at C1 check time]"
        )
    else:
        record("PASS", True, "UI disclaimer present in ToolsDrawer.tsx and AiAssistantDrawer.tsx")

    failures = [r for r in results if not r[1]]
    print("")
    print(f"commercial audit summary: {len(results) - len(failures)} passed, {len(failures)} failed, {len(advisories)} advisory")
    for advisory in advisories:
        print(f"ADVISORY (non-fatal): {advisory}")
    return 0 if not failures else 1


def run_generate(args: argparse.Namespace) -> int:
    root = Path(args.root).resolve()
    env = build_subprocess_env()
    try:
        cargo = resolve_tool(args.cargo, "cargo", Path.home() / ".cargo" / "bin" / "cargo")
        pnpm = resolve_tool(args.pnpm, "pnpm", Path.home() / ".local" / "bin" / "pnpm")
        data = collect_data(cargo, pnpm, root, env)
    except AuditError as exc:
        print(f"error: {sanitize(str(exc), root)}", file=sys.stderr)
        return 1

    root_pkgs = data["root_pkgs"]
    tauri_pkgs = data["tauri_pkgs"]
    npm_pkgs = data["npm_pkgs"]

    violations: list[str] = []
    for label, pkgs in (("rust-workspace", root_pkgs), ("tauri", tauri_pkgs), ("npm-prod", npm_pkgs)):
        for key, lic, reason in evaluate_packages(pkgs):
            violations.append(f"{label}: {key}: {lic!r}: {reason}")
    if violations:
        print("error: refusing to generate with license policy violations:", file=sys.stderr)
        for v in violations:
            print(f"  {v}", file=sys.stderr)
        return 1
    if not root_pkgs or not tauri_pkgs or not npm_pkgs:
        print("error: one or more dependency ecosystems resolved to zero packages", file=sys.stderr)
        return 1

    content = build_third_party_licenses(root_pkgs, tauri_pkgs, npm_pkgs)
    out_path = root / GENERATED_RELPATH
    out_path.write_text(content, encoding="utf-8", newline="\n")
    rust_union = {(p["name"], p["version"]) for p in root_pkgs + tauri_pkgs}
    print(
        f"generated {GENERATED_RELPATH}: rust_workspace={len(root_pkgs)} rust_tauri={len(tauri_pkgs)} "
        f"rust_union={len(rust_union)} npm_prod={len(npm_pkgs)} bytes={len(content.encode('utf-8'))}"
    )
    return 0


def run_self_test_command() -> int:
    failures = run_self_tests()
    if failures:
        print(f"FAIL: self-tests ({len(failures)} failure(s))")
        for failure in failures:
            print(f"  - {failure}")
        return 1
    print("PASS: self-tests (license evaluator, wording scanner, required files, broken fixtures)")
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Radome commercial-readiness audit: generate/verify THIRD_PARTY_LICENSES.md and legal/metadata checks."
    )
    parser.add_argument("--root", default=str(DEFAULT_ROOT), help="repository root (default: parent of scripts/)")
    parser.add_argument("--cargo", default=None, help="path to cargo executable (default: PATH or ~/.cargo/bin/cargo)")
    parser.add_argument("--pnpm", default=None, help="path to pnpm executable (default: PATH or ~/.local/bin/pnpm)")
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--generate", action="store_true", help="write THIRD_PARTY_LICENSES.md from current metadata")
    group.add_argument("--check", action="store_true", help="run all checks (default)")
    group.add_argument("--self-test", action="store_true", help="run built-in self-tests only")
    args = parser.parse_args(argv)

    if args.self_test:
        return run_self_test_command()

    root = Path(args.root).resolve()
    if not (root / "Cargo.toml").is_file():
        print(f"error: not a Radome repository root (Cargo.toml not found): {sanitize(str(root), root)}", file=sys.stderr)
        return 2

    if args.generate:
        return run_generate(args)
    return run_check(args)


if __name__ == "__main__":
    sys.exit(main())

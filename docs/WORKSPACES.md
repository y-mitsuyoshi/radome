# Multi-Workspace Management

Radome can keep multiple independent, Git-friendly workspaces on disk and
switch between them from the desktop sidebar. Each workspace is a normal
directory with its own `.radome/workspace.yaml`, `environments/`,
`collections/`, `specs/`, and optional encrypted vault
`.radome/secrets.vault.enc` (see `docs/TEAM_SHARING.md`). Nothing is synced to
a Radome cloud service.

## 1. Concepts

- **Workspace**: a local directory initialized/opened by Radome
  (`init_workspace_dir` creates `.radome/workspace.yaml`,
  `environments/base.yaml`, `collections/`, `specs/`). Multiple workspaces
  can coexist anywhere on the filesystem (for example personal, team, or
  customer workspaces).
- **Active workspace**: the workspace currently loaded in `AppCoreState`. The
  sidebar shows its name and path; switching replaces the active workspace
  root and AI policy, clears any unlocked team-vault slot (locking the vault),
  and refreshes the tree, environments, vault status, team policy, and recent
  workspace list.
- **Recent registry**: a small local JSON document listing saved workspace
  paths and display names. It stores **only** `{path, name}` entries plus
  `active_path` — never secrets, tokens, vault passphrases, or workspace
  contents.

## 2. Desktop UI Flow (Sidebar)

`apps/desktop/src/components/Sidebar.tsx` provides a workspace switcher:

- Toggle button: `data-testid="workspace-switcher-toggle"` opens the panel
  `data-testid="workspace-switcher-panel"` (re-fetches the list on open).
- List entries (`data-testid="workspace-item-<idx>"`): one-click switch
  (the active entry is disabled and marked **Active**; entries whose
  `.radome/workspace.yaml` no longer exists are marked **Missing**).
  Missing entries still appear so they can be removed from the list; their
  directories are **not** deleted.
- Remove button (`data-testid="workspace-remove-<idx>"`): removes a non-active
  entry from the recent list only ("Remove from list"). Removing the active
  workspace is rejected (`cannot remove the active workspace from the list`).
- **Open path…** (`data-testid="workspace-open"`): open an existing workspace
  directory by typing a path or using **Browse…** (`data-testid="workspace-browse"`,
  native directory picker via the Tauri dialog plugin).
- **New workspace…** (`data-testid="workspace-new"`): path + workspace name
  form that initializes a new workspace (`init_radome_workspace`).
- Empty state: "No saved workspaces yet." when the registry has no entries.
- All switcher labels are localized in English and Japanese
  (`apps/desktop/src/lib/i18n.ts`, `sidebar.workspace*` keys).

Store actions (`apps/desktop/src/store/useWorkspaceStore.ts`):
`refreshWorkspaces`, `switchWorkspace(path)` (delegates to `openWorkspace`),
`removeWorkspace(path)`, plus `workspaces` and `workspaceListError` state.
On switch/open/init, environment, vault status, team policy, tree, and
workspace list are refreshed. In dev/browser mock mode,
`apps/desktop/src/lib/mockIpc.ts` mirrors `list_workspaces` /
`remove_workspace_entry` with an in-memory workspace map.

## 3. Recent Registry Behavior & Locations

Implementation: `crates/radome-app-core/src/workspace_registry.rs`.

- Registry file JSON shape:
  `{ "schema_version": 1, "active_path": "<path|null>", "workspaces": [{ "path": "...", "name": "..." }] }`.
- Path resolution (`default_workspace_registry_path()`):
  1. `RADOME_WORKSPACE_REGISTRY` environment variable (full file path), else
  2. Windows: `%APPDATA%\Radome\workspaces.json`,
  3. macOS: `$HOME/Library/Application Support/Radome/workspaces.json`,
  4. Linux: `$XDG_CONFIG_HOME/radome/workspaces.json`, or
     `$HOME/.config/radome/workspaces.json` when `XDG_CONFIG_HOME` is unset.
- **Max 20 entries** (`MAX_REGISTRY_ENTRIES`), most-recent first. Opening or
  initializing a workspace moves it to the front, updates its stored name, and
  sets `active_path`.
- **Last-active restore**: on Tauri startup, `.setup()` configures the default
  registry path and calls `restore_last_workspace()`. If the saved active
  workspace still contains `.radome/workspace.yaml` and opens cleanly it is
  restored; otherwise `active_path` is cleared (the entries remain in the
  list).
- **Missing handling**: `list_workspaces` checks each entry for
  `.radome/workspace.yaml` and returns `available: false` (shown as Missing)
  while preserving the entry. The active workspace is always included first
  with `available: true`.
- **Robustness**: unreadable/corrupt registry files or unknown schema versions
  are treated as empty; save is atomic (temp file + rename); duplicate paths
  are collapsed. Registry failures never make workspace operations fail.
- **No secrets**: the registry never reads or stores workspace contents or
  credentials.

## 4. IPC, CLI, Server & Mock Notes

- **Tauri IPC**: `list_workspaces` and `remove_workspace_entry` are registered
  in `apps/desktop/src-tauri/src/lib.rs` (53 commands total in
  `generate_handler!`).
- **`radome-server`**: exposes the same `list_workspaces` /
  `remove_workspace_entry` bridge arms (53 IPC arms total). The server binary
  does not configure a workspace registry path by default and opens its demo
  workspace from `RADOME_DEMO_WORKSPACE`; the registry remains disabled
  unless `set_workspace_registry_path` is configured by an embedding caller
  or tests.
- **CLI**: `radome` is headless and takes `--workspace <dir>` (or current
  directory inference) per command instead of a persistent workspace
  switcher; it does not auto-restore via the desktop registry.
- **Dev mock IPC**: the browser mock maintains an in-memory workspace list
  seeded with `./workspace` and implements list/remove/open behavior; it never
  writes `workspaces.json`.

## 5. Limitations

- No remote/cloud sync and no shared team workspace registry; recent
  workspaces are local to the machine/user profile only.
- "Remove" only forgets the list entry — it never deletes workspace files,
  collections, or the encrypted vault. Delete directories manually if needed.
- The active workspace cannot be removed from the list; switch to another
  workspace first.
- Registry entries are path-based; moving/renaming a workspace directory
  shows it as Missing until re-opened via **Open path…** (the old entry can be
  removed separately).
- `radome-server` does not expose a persistent registry unless configured by
  the embedding application.

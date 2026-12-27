# Multi-Workspace Management

Radome can keep multiple independent, Git-friendly workspaces on disk and
switch between them from the sidebar in both the desktop app and the
browser/Docker UI (`radome-server`). Each workspace is a normal directory with
its own `.radome/workspace.yaml`, `environments/`, `collections/`, `specs/`,
and optional encrypted vault `.radome/secrets.vault.enc` (see
`docs/TEAM_SHARING.md`). Nothing is synced to a Radome cloud service.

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

## 2. Sidebar UI Flow (Desktop & Browser)

`apps/desktop/src/components/Sidebar.tsx` provides a workspace switcher that
works in the Tauri desktop app and in the browser UI served by `radome-server`:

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
  directory by typing a path or using **Browse…** (`data-testid="workspace-browse"`).
  The path input starts empty. **Browse…** uses the native Tauri dialog plugin
  and is a no-op in a plain browser — type the path manually there.
- **New workspace…** (`data-testid="workspace-new"`): path + workspace name
  form that initializes a new workspace (`init_radome_workspace`). Both inputs
  start empty (they are not prefilled with the current workspace path/name);
  submit is disabled until a non-blank path is entered. An init-mode hint
  explains that the path is on the machine running Radome (for example
  `./my-workspace` or `/workspace/my-workspace`). Initializing a path that
  already contains `.radome/workspace.yaml` fails with a clear error saying the
  workspace already exists and to open it instead, without overwriting the
  existing workspace.
- Workspace switcher action buttons stack vertically so the larger labels
  fit in both English and Japanese.
- Empty state: "No saved workspaces yet." when the registry has no entries.
- All switcher labels are localized in English and Japanese
  (`apps/desktop/src/lib/i18n.ts`, `sidebar.workspace*` keys).
- **Typography**: UI font sizes were raised overall by roughly 1–2 px
  (arbitrary 9 → 11 px, 10 → 12 px, 11 → 13 px; Tailwind `text-xs` 12 → 13 px,
  `text-sm` 14 → 15 px, `text-base` 16 → 17 px; CodeMirror editor 13 → 14 px).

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
- **Last-active restore**: on startup, both the Tauri `.setup()` and
  `radome-server` configure the default registry path and call
  `restore_last_workspace()`. If the saved active workspace still contains
  `.radome/workspace.yaml` and opens cleanly it is restored; otherwise
  `active_path` is cleared (the entries remain in the list). In
  `radome-server`, when there is no valid saved active workspace it falls back
  to opening/initializing `RADOME_DEMO_WORKSPACE` as `"Radome Docker Demo"`.
- **Initialization guards & path normalization**: initializing at a path that
  already contains `.radome/workspace.yaml` fails with a clear "already exists
  … open it instead" error and does not overwrite the existing workspace; an
  empty path is rejected and a blank name defaults to `"Radome Workspace"`.
  When records are created (init/open/restore) and for all path comparisons,
  paths are made absolute and lexically normalized (`.`/`..` components
  collapsed, trailing separators trimmed; Windows drive roots keep their
  separator). Legacy or hand-edited registry entries are listed as stored
  without being rewritten.
- **Missing handling**: `list_workspaces` checks each entry for
  `.radome/workspace.yaml` and returns `available: false` (shown as Missing)
  while preserving the entry. The active workspace is always included first
  with `available: true`.
- **Robustness**: unreadable/corrupt registry files or unknown schema versions
  are tolerated on load (treated as an empty list); the registry is saved via
  a temp file + rename (with an explicit replace fallback on Windows) so
  partially written files are avoided, though it is not fsynced; duplicate
  paths are collapsed. Registry save errors (for example a read-only config
  directory) are returned to the caller as errors. `list_workspaces`
  tolerates an unreadable or missing active-workspace metadata file: it
  returns the saved list with `current: null` and the active entry marked
  unavailable (`available: false`) instead of failing; in that situation
  `remove_workspace_entry` still succeeds for non-active entries.
- **No secrets**: the registry never reads or stores workspace contents or
  credentials.

## 4. IPC, CLI, Server & Mock Notes

- **Tauri IPC**: `list_workspaces` and `remove_workspace_entry` are registered
  in `apps/desktop/src-tauri/src/lib.rs` (69 commands total in
  `generate_handler!`).
- **`radome-server`**: exposes the same `list_workspaces` /
  `remove_workspace_entry` bridge arms (69 IPC arms total). The binary
  configures the workspace registry at startup: `main.rs` sets
  `ServerConfig.workspace_registry` from `default_workspace_registry_path()`
  (`RADOME_WORKSPACE_REGISTRY` override else the platform default; in the
  Docker image this resolves to `/home/radome/.config/radome/workspaces.json`).
  `ServerState::from_config` calls `restore_last_workspace()` when a registry
  path is configured and, if there is no valid saved active workspace, falls
  back to opening/initializing `RADOME_DEMO_WORKSPACE` as
  `"Radome Docker Demo"`. If the demo workspace metadata
  (`.radome/workspace.yaml`) is corrupt or unreadable during startup, the
  server logs a warning to stderr and starts without a workspace instead of
  crash-looping; a workspace can then be created or opened from the UI.
  Init/open auto-record into the registry, and
  `list_workspaces`, `remove_workspace_entry`, `init_radome_workspace`, and
  `open_radome_workspace` work over the HTTP IPC bridge in browser mode, so
  the Sidebar Workspaces switcher lists all saved workspaces in the Docker
  demo as it does in the Tauri app. Creating a new workspace keeps previous
  entries selectable; switching and removing non-active entries work; the
  active entry cannot be removed from the list; removing only forgets the
  registry entry (files stay on disk).
- **Docker persistence**: `docker-compose.yml` mounts named volumes
  `radome-workspace:/workspace` and
  `radome-config:/home/radome/.config/radome` (declared top-level) on the
  `radome` service, so workspaces under `/workspace` and the registry survive
  `docker compose up -d --build` and container recreation. Fresh named volumes
  are seeded from the image; `Dockerfile` creates
  `/home/radome/.config/radome` owned by user `radome`. In the browser demo,
  create new workspaces under `/workspace` (for example `./my-workspace` or
  `/workspace/my-workspace`) so they live on the persisted volume. To reset
  persisted data deliberately, run `docker compose down -v` (warning: deletes
  saved workspaces/config). **Browse…** is a native Tauri dialog and a no-op
  in a plain browser; type the path manually there.
- **CLI**: `radome` is headless and takes `--workspace <dir>` (or current
  directory inference) per command instead of a persistent workspace switcher;
  it has no startup auto-restore via the desktop registry.
- **Dev mock IPC**: the browser mock maintains an in-memory workspace list
  seeded with `./workspace` and implements list/remove/open behavior; it never
  writes `workspaces.json`.

## 5. Workspace Manager & Templates

The sidebar **Manage workspace…** button (`data-testid="workspace-manage-btn"`,
inside the Workspaces switcher panel) closes the switcher and opens the
**Workspace Manager** modal (`data-testid="workspace-manager-modal"`,
`apps/desktop/src/components/WorkspaceManagerModal.tsx`) with four tabs:

- **Active Workspace** (`config`): shows the active workspace path and edits
  its `name`, `description`, and `ai_policy` (`disabled` / `local_only` /
  `cloud_allowed`) via `update_workspace_config`, persisted to
  `.radome/workspace.yaml` (`description` is optional and omitted when unset).
  It also exports the active workspace inline (`export_workspace_collection`
  with secret masking) in Insomnia v4 JSON, Postman v2.1 JSON, OpenAPI 3.1
  YAML, or HAR 1.2 JSON.
- **Create New** (`create`): path + optional name and a starter template —
  `empty` (base environment only), `rest` (sample REST folders, requests, and
  environments), `graphql` (GraphQL query/mutation examples and variables), or
  `sandbox` (pre-wired for local mock/sandbox testing) — initialized via
  `init_workspace_with_template` (the legacy `init_radome_workspace` uses the
  empty template). Submit is disabled until a non-blank path is entered;
  **Browse…** is a native Tauri dialog and a no-op in a plain browser.
- **Open Existing** (`open`): opens an existing workspace path
  (`open_radome_workspace`), with **Browse…**.
- **Saved (N)** (`list`): lists registry entries with Active/Unavailable
  badges; non-active available entries can be opened/switched and non-active
  entries can be removed from the list (files stay on disk). The active entry
  has no Open button and its Remove action is disabled.

### Global variables

Global variables are shared across all environments and folders of every
workspace and form the lowest-precedence environment layer:
`Global < workspace base < sub-environment < folder override < runtime ephemeral`
(`EnvironmentStack::resolve_all` in `crates/radome-core/src/lib.rs`).
`get_global_variables` / `save_global_variables` read and write a persistent
YAML file (`schema_version`, `name: "global"`, `variables`):

- **Location** (`default_global_env_path()` in
  `crates/radome-app-core/src/workspace_registry.rs`): `RADOME_GLOBAL_ENV_PATH`
  (full file path) overrides the platform location; otherwise `global-env.yaml`
  sits next to the workspace registry (`workspaces.json`) in the platform
  config directory — in the Docker image
  `/home/radome/.config/radome/global-env.yaml`. `radome-server` and the Tauri
  `.setup()` both configure this path at startup.
- **UI**: **Vault & Env** (`EnvironmentVaultDrawer`) → **Global** tab
  (`data-testid="env-global-tab-btn"`, panel
  `data-testid="global-variables-panel"`): edit key/value rows and save
  (`data-testid="save-globals-btn"`). If no path is configured (for example
  under the dev mock IPC), values are kept in memory for the session only.

## 6. Limitations

- No remote/cloud sync and no shared team workspace registry; recent
  workspaces are local to the machine/user profile only (inside the Docker
  demo they live in the `radome-config` named volume).
- "Remove" only forgets the list entry — it never deletes workspace files,
  collections, or the encrypted vault. Delete directories manually if needed.
- The active workspace cannot be removed from the list; switch to another
  workspace first.
- Registry entries are path-based; moving/renaming a workspace directory
  shows it as Missing until re-opened via **Open path…** (the old entry can be
  removed separately).
- **Browse…** relies on the native Tauri dialog plugin and is a no-op in a
  plain browser; type the path manually in the browser/Docker UI.
- Path equality comparisons are case-sensitive; on case-insensitive
  filesystems, opening the same directory under different letter case may
  create a second registry entry.
- Dev mock IPC (`apps/desktop/src/lib/mockIpc.ts`) only trims paths and does
  not collapse `.`/`..` or normalize trailing separators the way the Rust
  backend does.
- In the Docker demo, paths are resolved inside the container: create
  workspaces under `/workspace` to keep them on the persistent
  `radome-workspace` volume. `docker compose down` keeps named volumes, while
  `docker compose down -v` deletes saved workspaces/config.

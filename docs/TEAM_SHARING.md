# Team Sharing & Encrypted Vault Guide

Radome workspaces are plain-text, Git-friendly directories plus an optional
passphrase-encrypted vault and Team Bundle format. This guide describes the
on-disk layout, UI/CLI flows, policy enforcement, and security caveats.

## 1. Git-Friendly Workspace Layout

Created by `init_workspace_dir` (`crates/radome-core/src/lib.rs`) and exposed
via `radome init` / desktop Init/Open Workspace:

```text
<workspace>/
├── .radome/
│   ├── workspace.yaml          # schema_version, id, name, ai_policy, description (optional)
│   ├── team-policy.yaml        # team/org policy, AI floor, prod guard, notes
│   └── secrets.vault.enc       # optional encrypted vault (ciphertext only)
├── environments/
│   ├── base.yaml               # auto-created; protected from deletion
│   └── <name>.yaml             # name, is_production, variables
├── collections/
│   ├── _folder.yaml            # optional folder headers/auth/variables
│   └── **/*.req.yaml           # RequestSpec YAML (LF-normalized)
└── specs/                      # OpenAPI/GraphQL/proto etc. (plain files)
```

- Files are written with LF newlines (`write_yaml_lf`) and atomic temp-file
  renames for YAML writes.
- Collection loading (`load_workspace_requests`) recurses `collections/`,
  merges `_folder.yaml` headers/auth/variables outer-to-inner, and skips
  symlinks.
- Environment variables support references: `{{ env.NAME }}`,
  `{{ secret.NAME }}`, or `$secret:NAME` (resolved from the vault/OS keyring
  when unlocked).
- **Active environment**: resolution order is `Global < Workspace base <
  Sub-environment < Folder override < Runtime ephemeral` (shown in the
  drawer). The active environment selection is UI
  session state (not written to `.radome/workspace.yaml`); on load the desktop
  picks an existing non-production environment (preferring `sandbox`) when the
  current selection is absent.
- **Global variables**: the lowest-precedence `Global` layer is stored in
  `global-env.yaml` (`get_global_variables` / `save_global_variables`).
  `RADOME_GLOBAL_ENV_PATH` overrides the path; otherwise the file sits next to
  `workspaces.json` in the platform config directory (in the Docker image
  `/home/radome/.config/radome/global-env.yaml`). Edit it in the
  Environment/Vault drawer **Global** tab.
- **Workspace metadata**: `.radome/workspace.yaml` stores `schema_version`,
  `id`, `name`, `ai_policy`, and an optional `description`; `name`,
  `description`, and `ai_policy` are editable from the Workspace Manager
  (`update_workspace_config`).

## 2. Encrypted Vault (`.radome/secrets.vault.enc`)

- **Format**: JSON envelope encrypted with **XChaCha20-Poly1305**; a random
  data-encryption key is wrapped by a passphrase-derived key using
  **Argon2id** (v0x13). Production KDF parameters: 64 MiB memory, 3 iterations,
  parallelism 4 (`KdfParams::PRODUCTION` in `crates/radome-crypto/src/lib.rs`);
  envelope includes KDF fields and `wrapped_dek_nonce_b64`/`wrapped_dek_b64`.
- **Passphrase handling**: never stored in the vault file or workspace; held
  in zeroizing buffers in memory; never logged. The desktop keeps the unlocked
  vault and hydrated secrets in memory until **Lock** or app exit.
- **File permissions**: written atomically with mode `0600` on Unix.
- **Operations** (desktop `EnvironmentVaultDrawer` → Vault tab; CLI):
  - Unlock existing vault or initialize a new one (`radome vault init/set`).
  - Lock (`radome` vault lock only in desktop; CLI is per-command).
  - Rotate passphrase: re-encrypts all entries under a fresh salt/DEK
    (`vault_rotate_passphrase`, `radome vault rotate --new-passphrase`).
  - Reveal/list/set/delete secret entries. CLI list prints key names only.
  - CLI passphrase source: `--passphrase` or `RADOME_VAULT_PASSPHRASE` env var;
    avoid passing secrets on shared shells/history.
- **Hardening in this release** (`crates/radome-app-core/src/vault_team.rs`,
  `crates/radome-crypto/src/lib.rs`):
  - Vault file size cap **4 MiB** (`MAX_VAULT_FILE_BYTES`).
  - Team vault KDF parameters must not exceed PRODUCTION values
    (65536 KiB / 3 / 4).
  - `.radome` directory and vault file must not be symlinks; vault must be a
    regular file; paths are normalized and traversal-rejected.
  - Clone-save-commit for vault updates: `slot.vault.clone()` → `updated.save(&slot.path)`
    → `slot.vault = updated` (secret set/delete paths in `vault_team.rs`).
- **Local secrets outside the team vault**: OS keyring/credential store when
  available; otherwise in-memory only for the session.

## 3. Team Policy (`.radome/team-policy.yaml`)

Fields: `schema_version`, `team_name`, `organization`, `ai_policy`,
`require_prod_confirmation`, `production_env_names` (default `production`,
`prod`), `default_headers`, `shared_notes`.

- **AI policy floor**: `effective_ai_policy(stored, requested)` returns the
  strictest of the workspace-persisted policy (`.radome/workspace.yaml`) and
  the requested/team policy, ordered `Disabled > LocalOnly > CloudAllowed`.
  Saving team policy via app-core and importing a bundle both clamp
  `ai_policy` with this function and can only tighten the in-memory policy;
  a bundle/UI action cannot loosen the workspace floor.
- **Production guard**: environments whose name matches
  `production_env_names` or have `is_production: true` trigger the desktop
  production banner and write-request confirmation modal.

## 4. Team Bundle Export / Import

`export_team_bundle(include_encrypted_vault)` and
`import_team_bundle(bundle_json, overwrite_existing)` in app-core, backed by
`TeamBundlePayload` version 1:

```json
{
  "bundleVersion": 1,
  "exportedAt": "<RFC3339>",
  "workspaceName": "...",
  "aiPolicy": "disabled|local_only|cloud_allowed",
  "teamPolicy": { "...": "optional TeamPolicy" },
  "environments": { "sandbox.yaml": { "...": "EnvironmentFile" } },
  "collections": { "path/req.req.yaml": "<text>" },
  "specs": { "openapi.yaml": "<text>" },
  "encryptedVaultJson": "<optional ciphertext envelope string>"
}
```

- **Export**:
  - Scrubs known secret values (length ≥ 4) from environment values,
    collection files, and spec files, replacing them with
    `{{ secret.NAME }}`; secret-looking environment keys with raw values are
    converted to `$secret:KEY`; `redactedSecretCount` reports redactions.
  - Skips symlinks in collections/specs; collections and specs are text files
    only (binary files skipped).
  - Optional encrypted vault inclusion exports only ciphertext after checking
    it parses as JSON with `wrapped_dek_b64`. No plaintext secrets are emitted.
  - Desktop UI shows request/environment counts and whether the vault was
    included (`TeamBundleExportDto`).
- **Import**:
  - Rejects bundles larger than 16 MiB (`MAX_REQUEST_BODY_BYTES`) and any
    `bundleVersion != 1`.
  - `overwriteExisting = false` (default in UI): existing files, policy, and
    vault are skipped and counted in `skippedExisting`; `true` overwrites.
  - Environment keys must be top-level `.yaml`/`.yml`; all relative paths are
    normalized and traversal-checked via `resolve_workspace_rel_path`.
  - Imported `teamPolicy.aiPolicy` is clamped with `effective_ai_policy`.
  - Imported vault must contain `wrapped_dek_b64`; on import the previous
    in-memory vault is locked so the user unlocks the new vault with the team
    passphrase (warnings returned in the result).
- **CLI**: `radome bundle export --workspace . --out bundle.json
  [--include-encrypted-vault]` and `radome bundle import bundle.json
  --workspace . [--overwrite]`. The CLI writes the same bundle format; review
  imported `.radome/team-policy.yaml` and `.radome/workspace.yaml` if using the
  CLI directly (the desktop app-core path performs policy clamping).

## 5. Desktop UI Flows

`EnvironmentVaultDrawer` has four tabs:

1. **Environments** (`env`): list/select active environment, mark production,
   edit variables, save `environments/<name>.yaml`, create/delete envs
   (`base` cannot be deleted), inspect merged variables.
2. **Global** (`global`): edit shared key/value rows and save
   `global-env.yaml` (`RADOME_GLOBAL_ENV_PATH` override, else next to
   `workspaces.json`; in Docker `/home/radome/.config/radome/global-env.yaml`).
3. **Vault Secrets** (`vault`): status card (path, KDF summary, lock state),
   unlock/initialize, lock, rotate passphrase, add/reveal/hide/delete secrets;
   secret values are masked in the list.
4. **Team & Sharing** (`team`): edit/save `.radome/team-policy.yaml`, export
   team bundle (checkbox to include encrypted `secrets.vault.enc`), paste and
   import bundle JSON with an overwrite checkbox.

Underlying app-core IPC/operations: `vault_status`,
`vault_unlock_or_init`, `vault_lock`, `vault_rotate_passphrase`,
`list/set/reveal/delete_vault_secret`, `get_global_variables`,
`save_global_variables`, `update_workspace_config`, `get_team_policy`,
`save_team_policy`, `export_team_bundle`, `import_team_bundle`, plus
environment CRUD.

## 6. Security Caveats & Git Guidance

- **Never commit plaintext secrets.** Commit `.radome/workspace.yaml`,
  `.radome/team-policy.yaml`, environments, collections, and specs with
  `{{ secret.* }}`/`$secret:*` references only. Do not commit passphrases,
  exported bundle JSON containing intentional data outside the encrypted vault,
  or CLI shell history with `--passphrase`.
- **Sharing the encrypted vault**: treat `.radome/secrets.vault.enc` as safe
  ciphertext only if the passphrase is strong and shared out-of-band. Anyone
  with the passphrase and a copy of the file can decrypt all entries. Rotate
  the passphrase (fresh salt/DEK) if a member leaves or the file/passphrase is
  exposed.
- **Trust the bundle source**: imports write arbitrary request/env/spec files
  into your workspace (traversal and symlink checks block escape, but content
  can execute when you later send requests or run scripts). Review diffs and
  imported scripts before running. Incoming team policies can only tighten the
  AI floor in app-core paths, but always inspect `.radome/team-policy.yaml`.
- **Web bridge hardening**: `radome-server` binds `127.0.0.1:1420` by default
  (`RADOME_BIND` override for containers), enforces a loopback `Host` allowlist
  (`localhost`, `127.0.0.1`, `[::1]`), and requires a per-boot bridge token
  with same-origin checks on IPC. The Docker demo sets `RADOME_BIND=0.0.0.0`
  inside the container while publishing only `127.0.0.1:1420` on the host.
- **Response payloads and history** are kept in memory/spill temp directories,
  not inside the workspace; stale spill files are cleaned at startup.

# Security Policy

## Supported versions

| Version | Supported |
| --- | --- |
| 0.1.x (current `main`) | Yes |
| Older pre-release snapshots / forks | No |

Radome is pre-1.0 software. Security fixes are developed on `main` and released
there; older snapshots do not receive backports.

## Reporting a vulnerability

Please report security vulnerabilities **privately**, not in a public issue.

1. Use GitHub's private vulnerability reporting / Security Advisories for this
   repository: <https://github.com/y-mitsuyoshi/radome/security/advisories/new>
   (Repository **Security** tab -> **Report a vulnerability**).
2. If that private channel is unavailable, open a minimal public issue asking
   for a private contact channel — **without exploit details, credentials, or
   personal data**.
3. Do not attach real API keys, vault passphrases, access tokens, or personal
   data. Use synthetic examples.
4. Please include: affected version/commit, component, reproduction steps,
   impact, and any suggested mitigation.

There is no dedicated security email address; GitHub Security Advisories is
the supported private reporting channel.

### What to expect

- Acknowledgement and triage on a best-effort basis (this is a
  community/maintainer-run project without a commercial SLA).
- We will coordinate a fix and disclosure timeline with you and credit
  reporters who wish to be credited.
- Please allow reasonable time for a fix before public disclosure.

## Scope

In scope (components in this repository):

- Rust crates: `radome-core`, `radome-crypto`, `radome-protocols`,
  `radome-auth`, `radome-script`, `radome-mock`, `radome-compat`, `radome-ai`,
  `radome-app-core`, `radome-cli`, `radome-server`, `radome-sandbox`
- Desktop shell and frontend: `apps/desktop/src-tauri`, `apps/desktop/src`
- Build, packaging, and dependency configuration (`Cargo.toml`, `deny.toml`,
  `scripts/check-licenses.mjs`, CI workflows)

Out of scope:

- Vulnerabilities in third-party services or APIs you choose to call, or in
  the upstream dependencies themselves (report those upstream; we still
  welcome notification so we can update our pins).
- Deliberately malicious workspaces, collections, or requests that a user
  imports or runs, or attacks that require an already-compromised local
  machine/account.
- Local denial of service against your own machine unless it bypasses a
  documented safety limit.
- Findings from automated scanners without a demonstrated impact.

## Security design summary

- **Local-first, zero telemetry**: no accounts, no analytics, no crash
  reporting, no background network calls. See `PRIVACY.md`.
- **Encrypted team vault**: `.radome/secrets.vault.enc` is encrypted with
  XChaCha20-Poly1305 using an Argon2id-derived key; passphrases are held in
  zeroizing buffers, never logged, and the vault file is written atomically
  (`0600` on Unix).
- **Secret hygiene**: secrets are redacted in `Debug` output, error messages,
  UI masks, request preview resolution, and stored request URLs (`final_url`);
  known secrets are scrubbed from AI prompts by `SecretScrubber` before any
  external request; workspace files intended for Git contain secret references
  (`{{ secret.NAME }}` / `$secret:NAME`), not plaintext values.
- **Script sandbox**: QuickJS-NG runs user scripts with memory, stack, and CPU
  time limits (defaults: 32 MiB, 256 KiB stack, 3,000 ms) and without host I/O
  globals.
- **Response content safety**: `safe_raw_content_type` serves only an audited
  allowlist of raster/media types; `image/svg+xml` raw responses enforce
  `Content-Security-Policy: default-src 'none'; sandbox` on both Tauri
  `radome-payload://` and `radome-server` `/__radome_payload` and are rendered
  only inside a sandboxed `<iframe sandbox="">`; active documents such as
  `text/html` and scripts are downgraded to `application/octet-stream`. The
  Tauri CSP restricts scripts/styles/frames and sets `object-src 'none'`,
  `base-uri 'none'`, `form-action 'none'`, and `freezePrototype: true`.
- **HTTP safety**: TLS verification via rustls with native root certificates;
  invalid-certificate bypass is limited to explicit per-host configuration;
  `authorization` and `cookie` headers are stripped on cross-origin redirects;
  RFC 7616 Digest 401 retry enforces same-origin validation; proxy
  configuration honors `NO_PROXY`; request/body sizes are bounded.
- **Path and IPC hardening**: payload URI/path parsing rejects traversal;
  migration and team-bundle import/export validate relative paths, clamp AI
  policies, and reject symlink/traversal components; the optional web bridge
  (`radome-server`) binds to loopback only and requires a per-boot bridge
  token compared in constant time.
- **Supply chain**: lockfiles are committed and CI builds use `--locked` /
  `--frozen-lockfile`; `cargo-deny` enforces license, advisory, ban, and source
  policies for both manifests; `scripts/check-licenses.mjs` audits all npm
  dependencies. See `LEGAL.md` and `THIRD_PARTY_NOTICES.md`.

# Changelog

All notable changes to **MyAgent** will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.2.0] - 2026-12-04

### Added
- **Encrypted Credential Vault (`vault.rs`, `CredentialVaultCard.tsx`, #6):** AES-256-GCM encrypted credential storage with AAD integrity, per-DB `vault_id` OS Keychain/DPAPI scoping, Argon2id master password mode, optional Windows Hello unlock, `Zeroizing` secret memory hygiene, and SQLite `PRAGMA synchronous = FULL` transactional persistence.
- **Zero-Secret-in-Prompt & Output Secret Scrubber (`scrubber.rs`, `packages/engine/src/scrubber.ts`, `SecurityAuditCard.tsx`, #7):** Multi-pass `aho-corasick` + regex + Base64/URL-encoded secret redaction, chunk-boundary-safe `StreamScrubber`, active PEM private-key discarding, opaque `vault://<id>` handle preservation, and trigger-enforced immutable SQLite `audit_logs` (migration v3).
- **3-Tier Filesystem Policy Guard & Shadow Backup (`fs_guard.rs`, `FolderPoliciesCard.tsx`, #8):** Handle-pinned (`cap-std`) `RO`, `RW-NoDelete` (with automatic pre-write Shadow Backups in `.myagent/trash-history/` and undoable one-click restore), and `Full` (with two-phase recursive `soft_delete`) policies, symlink/NTFS-junction escape blocking, ancestor protection for `.myagent` and nested roots, and SQLite migration v4 (`fs_policy_rules`, `fs_shadow_backups`).
- **AST Shell Command Guard, HITL Queue & Windows NTFS ACL (`command_guard.rs`, `CommandGuardCard.tsx`, #9):** Recursive-descent AST parser for PowerShell, Bash, and Cmd with obfuscation/scriptblock/subshell/option-path/shell-expansion/descendant-policy detection, `RW-NoDelete` delete & unbacked overwrite blocking, Human-in-the-Loop approval queue (`hitl_approvals`, migration v5), full secret scrubbing across all fields & decision notes, and optional scoped Windows NTFS `DENY Delete` (`(OI)(CI)(DE,DC)`) ACL protection (`fs_policy_ntfs_acls`).
- **Sandbox Manager (`sandbox.rs`, `SandboxManagerCard.tsx`, #10):** Auto-detection of Docker Engine, Podman, WSL2, and Windows Native runtimes; hardened containerized execution with policy-validated `:ro`/`:rw` mounts, resource caps, network toggle, and timeout cleanup; plus zero-config Windows **AppContainer** + **Job Objects** native kernel isolation with live isolation & timeout tests.
- **Playwright UI E2E Suite (`apps/desktop/e2e/`):** Stateful Tauri v2 IPC mock and 12 Chromium E2E tests covering navigation, i18n, Command Palette, Credential Vault, Secret Scrubber, Folder Policies, Command Guard/HITL, and Sandbox Manager.

## [0.1.0] - 2026-12-03

### Added
- **Unsloth-Style Application Shell & `NavRegistry` (#2):** 10 core tabs, collapsible sidebar, tab visibility management, layout persistence, and plugin tab registration.
- **Accessible Drag-and-Drop Sidebar (`@dnd-kit`, #3):** Pointer and keyboard-accessible sidebar tab reordering persisted in SQLite.
- **Bilingual i18n (`PL` / `EN`, #4):** Typed `i18next` namespaces, Polish plural rules, strict `eslint-plugin-i18next` enforcement, and separate AI response/memory language setting.
- **Live Hardware Telemetry, `Ctrl+K` Command Palette & Themes (#5):** Rust background telemetry monitor (CPU %, CPU temperature via HWiNFO64/OS/PDH, RAM, GPU %, 64-bit VRAM, GPU temperature via `nvidia-smi`), native `<dialog>` Command Palette, dark/light themes, and sectioned Settings UI.

## [0.0.1] - 2026-12-03

### Added
- **Architecture Research & Roadmap:** Created `MyAgent_reaserch.md` and `MyAgent_plan.md` covering Phases 0–10.
- **Monorepo Foundation (Phase 0):** Set up `pnpm` workspace (`apps/desktop`, `packages/engine`, `packages/shared`) and `Cargo` workspace (`apps/desktop/src-tauri`), plus `plugins/` and `skills/` directories.
- **Shared Contracts (`@myagent/shared`):** Added Zod schemas for `EngineHealth`, `RpcRequest`/`RpcResponse` (JSON-RPC 2.0), `SidecarStatus`, and supported languages (`pl`, `en`).
- **TypeScript Orchestrator Sidecar (`@myagent/engine`):** Implemented local `127.0.0.1` HTTP + WebSocket RPC server protected by a per-launch 256-bit Bearer token (`GET /health`, `POST /rpc`, `/ws`).
- **Tauri 2 Rust Core (`myagent-desktop`):**
  - Automatic `~/.myagent/` directory initialization (`models`, `memory`, `memory/.dreams`, `memory/.dreams/staging`, `skills`, `plugins`, `projects`, `trash-history`, `logs`).
  - Embedded SQLite database (`myagent.db`) in `WAL` mode with idempotent schema migrations (`schema_migrations`, `app_preferences`, `audit_logs`).
  - `ProcessSupervisor` with free-port allocation, watchdog auto-restart, and clean shutdown on exit.
  - Bootstrap UI (`React 19 + Vite + Tailwind CSS v4`) verifying IPC and sidecar health.
- **Tooling & Tests:** Configured ESLint (including `eslint-plugin-i18next`), Prettier, `rustfmt`, `clippy`, Vitest suites (`shared`, `engine`, `desktop`), and Cargo unit tests.
- **Documentation:** Added `README.md` (English), `ReadmePL.md` (Polish), and `CHANGELOG.md`.

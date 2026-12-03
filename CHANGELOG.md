# Changelog

All notable changes to **MyAgent** will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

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

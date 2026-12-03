# Contributing to MyAgent

Thank you for your interest in contributing to MyAgent! This guide outlines our development workflow, coding conventions, and pull request guidelines.

## Code of Conduct

This project follows the [Contributor Covenant Code of Conduct](CODE_OF_CONDUCT.md). By participating, you agree to uphold this code. Please report unacceptable behavior through [GitHub Issues](https://github.com/Finfinder/MyAgent/issues).

## Security

If you discover a security vulnerability, **do NOT open a public issue**. Instead, report it privately through [GitHub Security Advisories](https://github.com/Finfinder/MyAgent/security/advisories/new). See [SECURITY.md](SECURITY.md) for details.

## Issues and Linking

- Report bugs and feature requests via GitHub Issues: https://github.com/Finfinder/MyAgent/issues
- Link related work in commits and pull requests with `Refs #123`, `Fixes #123`, or `Closes #123`.
- Keep commit messages concise, imperative, and in English (e.g., `Add drag-and-drop sidebar registry`, `Fix SQLite WAL migration check`).

---

## Getting Started

### Prerequisites

| Tool | Recommended Version | Notes |
|------|---------------------|-------|
| [Node.js](https://nodejs.org/) | 22.x LTS or newer | Runtime for frontend & engine sidecar |
| [pnpm](https://pnpm.io/) | 10.x+ | Workspace package manager |
| [Rust](https://www.rust-lang.org/) | Stable (1.85+) | Required for Tauri 2 Core |
| [Git](https://git-scm.com/) | Latest | Version control |

### Clone and Install

```bash
git clone https://github.com/Finfinder/MyAgent.git
cd MyAgent

# Install workspace dependencies
pnpm install

# Build all packages (shared, engine, desktop)
pnpm build

# Run JS/TS and Rust tests
pnpm test

# Run linters (ESLint + Cargo Clippy)
pnpm lint

# Launch Tauri 2 desktop app in development mode
pnpm dev
```

---

## Project Architecture

MyAgent is structured as a monorepo combining a **Tauri 2 (Rust)** desktop core, a **React 19 + TypeScript** frontend, and a **Node.js/TypeScript** orchestration sidecar:

```text
├── apps/
│   └── desktop/
│       ├── src/                 # React 19 + TypeScript + Tailwind CSS v4 UI
│       ├── tests/               # Frontend Vitest tests
│       └── src-tauri/           # Rust Core (SQLite WAL, Process Supervisor, Security)
├── packages/
│   ├── engine/                  # TypeScript Orchestrator Sidecar (HTTP/WS JSON-RPC 2.0)
│   └── shared/                  # Shared Zod schemas & IPC/RPC contracts
├── plugins/                     # Built-in and community plugins
├── skills/                      # Reusable SKILL.md modules (agentskills.io)
├── MyAgent_reaserch.md          # Architecture research & technology evaluation
└── MyAgent_plan.md              # Phased implementation roadmap (Phases 0–10)
```

---

## Coding Conventions

### TypeScript & React Guidelines

- **Strict Typing**: No implicit `any`. Always provide explicit types for component props, function parameters, and RPC/IPC contracts (`@myagent/shared`).
- **Bilingual UI (PL / EN)**: Do not hardcode user-facing strings in components. Use `i18next` translation keys for both Polish and English.
- **Formatting & Linting**: Run `pnpm format` and `pnpm lint` before committing.

### Rust Guidelines

- **Safety & Error Handling**: Prefer explicit `Result<T, E>` error propagation over `.unwrap()` in production paths.
- **Security Boundaries**: Keep filesystem policy enforcement, credential vault access, and process supervision inside `src-tauri/`.
- **Formatting & Clippy**: Code must pass `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings`.

### File Encoding

- All source files must be encoded in **UTF-8 without BOM** using **LF** line endings.

---

## Pull Request Guidelines

Before submitting a pull request, ensure:

1. **Build and typecheck pass cleanly**: `pnpm build && pnpm typecheck`
2. **All tests pass**: `pnpm test` (Vitest + `cargo test`)
3. **Linters pass with zero errors**: `pnpm lint`
4. **Commit messages**: Use clear, concise imperative English summaries.
5. **Changelog updated**: Document your changes under `CHANGELOG.md`.
6. **Documentation**: Update `README.md` / `ReadmePL.md` if your PR introduces new features or configuration requirements.

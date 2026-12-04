# MyAgent

> **Language:** English | [Polski (ReadmePL.md)](./ReadmePL.md)

**MyAgent** is a local-first desktop AI workspace and autonomous agent manager built with **Tauri 2 (Rust)**, **React 19 / TypeScript**, and native C++ inference sidecars (`llama.cpp`, `stable-diffusion.cpp`, `whisper.cpp`).

It combines local model hosting, smart multi-provider routing (OmniRoute-style), bilingual UI (**PL / EN**), sandboxed & policy-guarded system access, local hybrid RAG, an agent **Kanban** board, **CLI/IDE bridges** (OpenCode, Hermes, VS Code), and a self-improving memory & **Dreaming** consolidation system inspired by **OpenClaw** and **Hermes Agent**.

---

## Implemented So Far (`v0.2.0`)

### Phase 0 & Phase 1 — Core Foundation & Bilingual Shell (`v0.0.1` – `v0.1.0`)
- **Tauri 2 + Rust Core & Authenticated TS Sidecar:** Local `~/.myagent/` directory bootstrap, SQLite (`WAL` mode) with migrations, Process Supervisor with watchdog auto-restart, and per-launch 256-bit Bearer-authenticated HTTP/WebSocket JSON-RPC 2.0 sidecar.
- **Unsloth-Style Shell & `NavRegistry`:** All 10 core tabs (*Models, Chats, Projects, Images, Video, Translator, RAG, Agents, Kanban, Settings*), collapsible compact mode, tab visibility toggles, layout reset, and dynamic plugin tab registration.
- **Accessible Drag-and-Drop Sidebar (`@dnd-kit`):** Smooth mouse/touch and keyboard-accessible sidebar tab reordering persisted in SQLite while preserving hidden and plugin tabs.
- **Bilingual i18n from Day 1 (`PL` / `EN`):** Typed `i18next` namespaces with Polish pluralization (`_one`, `_few`, `_many`), strict ESLint `i18next/no-literal-string` enforcement, instant UI language switching, and a separate default AI response & memory language preference.
- **Live Hardware Telemetry & Temperatures:** Non-blocking Rust background monitor exposing CPU %, CPU temperature (via HWiNFO64 Shared Memory, OS sensors, or Windows PDH ACPI), RAM, GPU %, VRAM (64-bit), and GPU temperature (`nvidia-smi`) in the sidebar footer and Hardware Settings.
- **Command Palette (`Ctrl+K`), Themes & Settings Sections:** Native modal `<dialog>` combobox palette for quick tab navigation and actions, Unsloth-inspired dark & light themes, and structured Settings (**General**, **Hardware & GPU**, **Security**, **Diagnostics & Logs**).

### Phase 2 — Hard Security, Credential Vault & Sandbox (`v0.2.0`)
- **Encrypted Credential Vault (`vault.rs`):** Zero-plaintext AES-256-GCM encryption (with AAD integrity binding) for API keys, website logins, email accounts, cloud drives, and SSH/custom secrets. Supports OS Keychain/DPAPI (scoped per database `vault_id`), Argon2id master password locking, optional Windows Hello biometric unlock, and automatic memory zeroization (`zeroize`).
- **Zero-Secret-in-Prompt & Output Secret Scrubber (`scrubber.rs`, `engine/scrubber.ts`):** High-speed multi-pass redaction (`aho-corasick` + regex + Base64/URL-encoded leak detection + chunk-boundary-safe `StreamScrubber` + active PEM discarding) preserving opaque `vault://<id>` handles while stripping accidental plaintext secrets from prompts, tool outputs, terminal streams, and HITL decision notes. Backed by SQLite trigger-enforced immutable `audit_logs`.
- **3-Tier Filesystem Policy Guard & Shadow Backup (`fs_guard.rs`):** Handle-pinned (`cap-std`) enforcement of `RO`, `RW-NoDelete` (with automatic pre-write Shadow Backups in `.myagent/trash-history/` and one-click undoable restore), and `Full` (with optional two-phase recursive `soft_delete`). Blocks TOCTOU directory swaps, symlink/NTFS-junction escapes, truncate-to-zero renames, and ancestor tampering on `.myagent` or nested policy roots.
- **PowerShell / Bash / Cmd AST Command Guard, HITL Queue & NTFS ACL (`command_guard.rs`):** Recursive-descent AST lexer/parser classifying commands (`read`, `write`, `network`, `destructive`), defeating backtick/backslash/caret obfuscation, PowerShell scriptblocks (`{ ... }`), nested shells, option-bound paths, shell expansions (`$VAR`, `~`, wildcards), and descendant policy bypasses. Blocks deletes/unbacked overwrites under `RW-NoDelete`, routes high-risk commands to a Human-in-the-Loop (HITL) approval queue (`hitl_approvals`), and offers optional scoped Windows NTFS `DENY Delete` (`(OI)(CI)(DE,DC)`) ACL protection.
- **Sandbox Manager (`sandbox.rs`):** Auto-detects Docker Engine, Podman, WSL2, and zero-config Windows Native isolation.
  - **Containerized Mode (Docker / Podman):** Hardened ephemeral containers (`--cap-drop=ALL`, `--read-only`, `--security-opt=no-new-privileges`, CPU/RAM/PID limits, `--network none` toggle, policy-validated `:ro`/`:rw` mounts, forced `rm -f` on timeout).
  - **Zero-Config Native Windows Mode:** Per-run **Windows AppContainer** profile & SID + isolated ephemeral scratch directory + minimal sanitized environment + **Windows Job Objects** (memory, CPU hard cap, active process limit, `KILL_ON_JOB_CLOSE`) + kernel-level network capability control.
- **Automated Test Coverage:** Rust unit & live Windows kernel isolation tests (`30` tests), Vitest unit/schema/i18n suites (`35` tests), and Playwright Chromium UI E2E suite (`12` tests).

---

## Planned Capabilities (Upcoming Phases)

- **Local & Cloud Models:** Host GGUF models from Hugging Face via `llama.cpp`, plus a local OpenAI-compatible gateway (`/v1/*`) with multi-account rotation and smart fallback (*Local → Subscription → API → Free*).
- **Media & Local RAG:** Local Images (`stable-diffusion.cpp` / ComfyUI), Video (Wan / LTX-Video), 4-mode Translator (`whisper.cpp` + OCR), and embedded **LanceDB** hybrid RAG (Vector + Tantivy BM25 + BGE-M3).
- **Persistent Learning, Skills & Dreaming:**
  - Human-readable `USER.md`, `MEMORY.md`, `DREAMS.md`, and `recall.sqlite`.
  - Hybrid 3-phase **Light → REM → Deep** dreaming cycle with 6-factor scoring, promotion gates, untrusted-source quarantine, and Morning Review staging UI.
  - Automatic `SKILL.md` (`agentskills.io`) synthesis and modular plugin SDK.
- **Agents, Kanban & CLI/IDE Ecosystem:** Multi-agent Kanban board plus bidirectional integration with **OpenCode** (ACP / `opencode serve`), **Hermes**, **VS Code**, and **MCP**.

---

## Architecture Overview

```text
apps/desktop/          # Tauri 2 (Rust Core: SQLite WAL, Vault, Scrubber, FS Guard, AST Command Guard, Sandbox, Telemetry) + React 19 UI + Playwright E2E
packages/engine/       # TypeScript Orchestrator Sidecar (Authenticated HTTP/WS JSON-RPC 2.0 + Prompt/Output Scrubber)
packages/shared/       # Shared Zod schemas and IPC/RPC contracts
plugins/               # Built-in and user plugins
skills/                # Reusable SKILL.md modules
```

- Detailed architecture research: [MyAgent_reaserch.md](./MyAgent_reaserch.md)
- Full implementation plan: [MyAgent_plan.md](./MyAgent_plan.md)
- Release history: [CHANGELOG.md](./CHANGELOG.md)

---

## Roadmap (Condensed)

| Phase | Milestone | Status |
| :--- | :--- | :---: |
| **Phase 0** | Monorepo, Tauri 2 + Rust Core, SQLite (WAL), Authenticated TS Sidecar RPC, CI/Lint/Tests | ✅ Done |
| **Phase 1** | Unsloth-style UI Shell, Drag-and-Drop Sidebar, Bilingual i18n (PL/EN), Hardware Telemetry & `Ctrl+K` Palette | ✅ Done |
| **Phase 2** | Encrypted Credential Vault, Secret Scrubber, 3-tier FS Policy Guard, AST Command Guard + HITL, Sandbox Manager | ✅ Done |
| **Phase 3** | Models Tab (`llama.cpp` + Hugging Face Hub) & OmniRoute-style Multi-Provider Gateway | 🔜 Next |
| **Phase 4** | Chats & Projects Workspaces | ⏳ Planned |
| **Phase 5** | Local Hybrid RAG (LanceDB + Tantivy BM25 + BGE-M3 + optional Docling) | ⏳ Planned |
| **Phase 6** | Images (`stable-diffusion.cpp` / ComfyUI), Video (Wan/LTX), Multimodal Translator (`whisper.cpp`) | ⏳ Planned |
| **Phase 7** | Memory (`USER.md` / `MEMORY.md`), Skills (`SKILL.md`), Plugins SDK & Hybrid Dreaming Engine | ⏳ Planned |
| **Phase 8** | Autonomous Agents & Kanban Task Board | ⏳ Planned |
| **Phase 9** | CLI/IDE Bridges (OpenCode, Hermes, VS Code, MCP) + Cloud Drives, Email & Authenticated Web | ⏳ Planned |
| **Phase 10** | Security Red-Teaming, E2E Tests, Performance Profiling & v1.0 Release | ⏳ Planned |

---

## Quick Start (Development)

### Prerequisites
- **Node.js** `>= 22` and **pnpm** `>= 10`
- **Rust** (`rustc` / `cargo`) and **Tauri 2** system prerequisites (WebView2 on Windows)

### Commands
```bash
pnpm install        # Install workspace dependencies
pnpm build          # Build shared, engine, and desktop frontend
pnpm typecheck      # Run TypeScript typechecks across all packages
pnpm test           # Run Vitest (JS/TS) and Cargo (Rust) test suites
pnpm test:e2e       # Run Playwright Chromium UI E2E tests
pnpm lint           # Run ESLint and Cargo Clippy
pnpm dev            # Launch Tauri 2 desktop app with TypeScript sidecar
```

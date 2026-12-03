# MyAgent

> **Language:** English | [Polski (ReadmePL.md)](./ReadmePL.md)

**MyAgent** is a local-first desktop AI workspace and autonomous agent manager built with **Tauri 2 (Rust)**, **React 19 / TypeScript**, and native C++ inference sidecars (`llama.cpp`, `stable-diffusion.cpp`, `whisper.cpp`).

It combines local model hosting, smart multi-provider routing (OmniRoute-style), bilingual UI (**PL / EN**), sandboxed & policy-guarded system access, local hybrid RAG, an agent **Kanban** board, **CLI/IDE bridges** (OpenCode, Hermes, VS Code), and a self-improving memory & **Dreaming** consolidation system inspired by **OpenClaw** and **Hermes Agent**.

---

## Implemented So Far (`v0.1.0`)

- **Tauri 2 + Rust Core & Authenticated TS Sidecar:** Local `~/.myagent/` directory bootstrap, SQLite (`WAL` mode) with migrations, Process Supervisor with watchdog auto-restart, and per-launch 256-bit Bearer-authenticated HTTP/WebSocket JSON-RPC 2.0 sidecar.
- **Unsloth-Style Shell & `NavRegistry`:** All 10 core tabs (*Models, Chats, Projects, Images, Video, Translator, RAG, Agents, Kanban, Settings*), collapsible compact mode, tab visibility toggles, layout reset, and dynamic plugin tab registration.
- **Accessible Drag-and-Drop Sidebar (`@dnd-kit`):** Smooth mouse/touch and keyboard-accessible sidebar tab reordering persisted in SQLite while preserving hidden and plugin tabs.
- **Bilingual i18n from Day 1 (`PL` / `EN`):** Typed `i18next` namespaces with Polish pluralization (`_one`, `_few`, `_many`), strict ESLint `i18next/no-literal-string` enforcement, instant UI language switching, and a separate default AI response & memory language preference.
- **Live Hardware Telemetry & Temperatures:** Non-blocking Rust background monitor exposing CPU %, CPU temperature (via HWiNFO64 Shared Memory, OS sensors, or Windows PDH ACPI), RAM, GPU %, VRAM (64-bit), and GPU temperature (`nvidia-smi`) in the sidebar footer and Hardware Settings.
- **Command Palette (`Ctrl+K`), Themes & Settings Sections:** Native modal `<dialog>` combobox palette for quick tab navigation and actions, Unsloth-inspired dark & light themes, and structured Settings (**General**, **Hardware & GPU**, **Diagnostics & Logs**).

---

## Planned Capabilities (Upcoming Phases)

- **Security-First Execution:**
  - **Encrypted Credential Vault** (OS DPAPI/Keychain + SQLCipher, *Zero-Secret-in-Prompt* policy) for API keys, cloud drives (OneDrive/GDrive), email (IMAP/SMTP/OAuth), and authenticated websites.
  - **Sandbox Mode** (Docker/Podman or zero-config Windows AppContainer + Job Objects).
  - **System Mode** with 3-tier folder permissions (`Read-Only`, `Read/Write without Delete` + automatic Shadow Backup, `Full`) and PowerShell/Terminal Command Guard.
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
apps/desktop/          # Tauri 2 (Rust Core: SQLite WAL, Process Supervisor, Telemetry, Security) + React 19 UI
packages/engine/       # TypeScript Orchestrator Sidecar (Authenticated HTTP/WS JSON-RPC 2.0)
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
| **Phase 2** | Encrypted Credential Vault, 3-tier FS Policy Guard, PowerShell Guard, Sandbox Manager | 🔜 Next |
| **Phase 3** | Models Tab (`llama.cpp` + Hugging Face Hub) & OmniRoute-style Multi-Provider Gateway | ⏳ Planned |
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
pnpm test           # Run Vitest (JS/TS) and Cargo (Rust) test suites
pnpm lint           # Run ESLint and Cargo Clippy
pnpm dev            # Launch Tauri 2 desktop app with TypeScript sidecar
```

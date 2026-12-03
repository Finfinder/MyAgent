# Security Policy

## Supported Versions

MyAgent is currently in active early development (`0.x`). Only the latest release on the default branch receives security updates.

| Version | Supported          |
|---------|--------------------|
| 0.0.x   | :white_check_mark: |

## Reporting a Vulnerability

**Please do NOT report security vulnerabilities through public issues, pull requests, or discussions.**

Instead, report them privately using [GitHub Security Advisories](https://github.com/Finfinder/MyAgent/security/advisories/new).

### What to Include

To help us triage and resolve the issue quickly, please include:

- **Description** of the vulnerability and its potential impact
- **Affected component** (Rust Core / Tauri IPC, Credential Vault / DPAPI / SQLCipher, FS Policy Guard, Sandbox Manager, TypeScript Orchestrator RPC, CLI/IDE bridges, Cloud/Email/Web connectors, or Memory/Dreaming quarantine)
- **Steps to reproduce** or a proof-of-concept (if possible)
- **Affected version(s)** of MyAgent
- **Any suggested mitigation** or fix (optional)

### Response Timeline

| Stage | Target |
|-------|--------|
| Initial acknowledgment | Within 48 hours |
| Triage and severity assessment | Within 1 week |
| Fix development and testing | Varies by severity |
| Patch release | As soon as a fix is verified |

We will keep you informed of progress throughout the process.

## Scope

### In Scope

- MyAgent desktop shell (`apps/desktop`) and Rust Core (`src-tauri`)
- Local RPC authentication, process supervision, and IPC boundaries
- Credential Vault encryption, Zero-Secret-in-Prompt enforcement, and output secret scrubbing
- Filesystem Policy Guard (`RO`, `RW-NoDelete`, `Full`), Shadow Backup, and PowerShell/Terminal Command Guard
- Sandbox isolation and external connector boundaries (MCP, ACP, Playwright, IMAP/SMTP, cloud drives)
- Memory poisoning protections and Dreaming untrusted-source quarantine

### Out of Scope

Please report vulnerabilities in third-party libraries or external runtimes directly to their upstream maintainers:

| Dependency | Report To |
|------------|-----------|
| Tauri | https://github.com/tauri-apps/tauri/security |
| React / React DOM | https://github.com/facebook/react/issues |
| Vite | https://github.com/vitejs/vite/security |
| llama.cpp | https://github.com/ggml-org/llama.cpp/security |
| stable-diffusion.cpp | https://github.com/leejet/stable-diffusion.cpp/issues |
| SQLite / rusqlite | https://github.com/rusqlite/rusqlite/issues |

If a vulnerability in a third-party dependency affects MyAgent specifically (e.g., through insecure configuration or usage), that **is** in scope.

## Disclosure Policy

- We follow **coordinated disclosure**: we will work with you to understand and address the issue before any public disclosure.
- Credit will be given to the reporter in the release notes (unless you prefer to remain anonymous).
- We aim to release a fix before or simultaneously with public disclosure.

## Safe Harbor

We consider security research conducted in good faith to be authorized and will not pursue legal action against researchers who:

- Act in good faith to avoid privacy violations, destruction of data, and disruption of services
- Only interact with accounts they own or with explicit permission of the account holder
- Report vulnerabilities through the process described above
- Do not exploit a vulnerability beyond what is necessary to demonstrate the issue

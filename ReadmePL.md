# MyAgent

> **Język:** [English (README.md)](./README.md) | Polski

**MyAgent** to lokalna aplikacja desktopowa typu *local-first* do zarządzania modelami AI oraz autonomicznymi agentami, zbudowana w oparciu o **Tauri 2 (Rust)**, **React 19 / TypeScript** oraz natywne sidecary C++ (`llama.cpp`, `stable-diffusion.cpp`, `whisper.cpp`).

Łączy w sobie lokalne hostowanie modeli, inteligentny router wielu dostawców (w stylu OmniRoute), dwujęzyczny interfejs (**PL / EN**), piaskownicę oraz kontrolowany dostęp do systemu, lokalny hybrydowy **RAG**, tablicę **Kanban** dla agentów, integracje **CLI/IDE** (OpenCode, Hermes, VS Code) oraz system uczenia się, skilli i nocnej konsolidacji pamięci **Dreaming** (synteza **OpenClaw** + **Hermes Agent**).

---

## Zaimplementowano dotychczas (`v0.1.0`)

- **Rdzeń Tauri 2 (Rust) i uwierzytelniony Sidecar TS:** Automatyczna inicjalizacja katalogu `~/.myagent/`, lokalna baza SQLite (`WAL`) z migracjami, Process Supervisor z automatycznym restartem oraz lokalny serwer HTTP/WebSocket JSON-RPC 2.0 chroniony 256-bitowym tokenem Bearer.
- **Szkielet UI (Unsloth-style) i `NavRegistry`:** Wszystkie 10 zakładek (*Modele, Chaty, Projekty, Obrazy, Wideo, Tłumacz, RAG, Agenci, Kanban, Ustawienia*), tryb zwinięty (kompaktowy), ukrywanie zakładek, reset układu oraz dynamiczna rejestracja zakładek z wtyczek.
- **Dostępne przeciągane menu boczne (`@dnd-kit`):** Płynne sortowanie zakładek myszą i klawiaturą (A11y) z trwałym zapisem w SQLite oraz zachowaniem ukrytych i wyrejestrowanych zakładek wtyczek.
- **Dwujęzyczność od pierwszego dnia (`PL` / `EN`):** Typowane namespace'y `i18next` z pełną polską pluralizacją (`_one`, `_few`, `_many`), wymuszona reguła ESLint `i18next/no-literal-string`, natychmiastowe przełączanie języka UI oraz osobne ustawienie języka odpowiedzi AI i pamięci.
- **Telemetria sprzętowa na żywo i temperatury:** Nieblokujący monitor w tle w Rust odczytujący CPU %, temperaturę CPU (HWiNFO64 Shared Memory, czujniki OS oraz Windows PDH ACPI), RAM, GPU %, VRAM (64-bit) i temperaturę GPU (`nvidia-smi`) w stopce menu oraz w Ustawieniach sprzętu.
- **Paleta komend (`Ctrl+K`), motywy i sekcje Ustawień:** Natywna modalna paleta komend (`<dialog>` combobox) do szybkiej nawigacji i akcji, ciemny (Unsloth-style) oraz jasny motyw, a także podział Ustawień na sekcje **Ogólne**, **Sprzęt i GPU** i **Diagnostyka i Logi**.

---

## Planowane możliwości (kolejne fazy)

- **Bezpieczeństwo jako fundament:**
  - **Szyfrowany Sejf Poświadczeń** (DPAPI/Keychain + SQLCipher, zasada *Zero-Secret-in-Prompt*) dla kluczy API, chmur (OneDrive/GDrive), poczty (IMAP/SMTP/OAuth) i stron wymagających logowania.
  - **Tryb Piaskownicy** (Docker/Podman lub natywny Zero-Config Windows AppContainer + Job Objects).
  - **Tryb Systemowy** z 3 poziomami uprawnień dla dysków/folderów (`Tylko odczyt`, `Odczyt i zapis bez usuwania` + automatyczny Shadow Backup, `Pełny dostęp`) oraz strażnikiem komend PowerShell/Terminal.
- **Modele lokalne i chmurowe:** Pobieranie i uruchamianie modeli GGUF z Hugging Face przez `llama.cpp` oraz lokalna bramka kompatybilna z OpenAI (`/v1/*`) z rotacją kont i inteligentnym fallbackiem (*Lokalny → Subskrypcja → API → Darmowy*).
- **Multimedia i lokalny RAG:** Lokalne generowanie obrazów (`stable-diffusion.cpp` / ComfyUI), wideo (Wan / LTX-Video), 4-trybowy Tłumacz (`whisper.cpp` + OCR) oraz osadzony hybrydowy **RAG** na **LanceDB** (Vector + Tantivy BM25 + BGE-M3).
- **Trwałe uczenie się, Skille i „Dreaming”:**
  - Czytelne pliki pamięci `USER.md`, `MEMORY.md`, `DREAMS.md` oraz krótkoterminowy `recall.sqlite`.
  - Hybrydowy, trzyetapowy cykl **Light → REM → Deep** z 6-czynnikowym scoringiem, progami promocji, kwarantanną źródeł niezaufanych i panelem porannego przeglądu zmian (*Staging Review*).
  - Automatyczne tworzenie umiejętności `SKILL.md` (`agentskills.io`) oraz modułowy system wtyczek.
- **Agenci, Kanban i ekosystem CLI/IDE:** Tablica Kanban dla zespołów agentów oraz dwukierunkowa współpraca z **OpenCode** (ACP / `opencode serve`), **Hermes**, **VS Code** i serwerem **MCP**.

---

## Architektura projektu

```text
apps/desktop/          # Tauri 2 (Rdzeń Rust: SQLite WAL, Process Supervisor, Telemetria, Bezpieczeństwo) + UI React 19
packages/engine/       # Sidecar orkiestracji TypeScript (uwierzytelnione HTTP/WS JSON-RPC 2.0)
packages/shared/       # Współdzielone schematy Zod i kontrakty IPC/RPC
plugins/               # Wbudowane i własne wtyczki
skills/                # Reużywalne umiejętności SKILL.md
```

- Szczegółowy research technologiczny: [MyAgent_reaserch.md](./MyAgent_reaserch.md)
- Pełny plan implementacji: [MyAgent_plan.md](./MyAgent_plan.md)
- Historia zmian: [CHANGELOG.md](./CHANGELOG.md)

---

## Skrócona Roadmapa

| Faza | Kamień milowy | Status |
| :--- | :--- | :---: |
| **Faza 0** | Monorepo, Tauri 2 + Rdzeń Rust, SQLite (WAL), uwierzytelniony Sidecar TS RPC, Lint/Testy | ✅ Ukończono |
| **Faza 1** | Szkielet UI (Unsloth-style), menu Drag & Drop, dwujęzyczność PL/EN, telemetria CPU/RAM/GPU/VRAM i paleta `Ctrl+K` | ✅ Ukończono |
| **Faza 2** | Szyfrowany Sejf Poświadczeń, 3-poziomowy FS Guard, PowerShell Guard, Piaskownica | 🔜 Następna |
| **Faza 3** | Zakładka „Modele” (`llama.cpp` + Hugging Face) oraz bramka wielodostawcowa (OmniRoute) | ⏳ Planowana |
| **Faza 4** | Moduły „Chaty” i „Projekty” | ⏳ Planowana |
| **Faza 5** | Lokalny hybrydowy RAG (LanceDB + Tantivy BM25 + BGE-M3 + opcjonalny Docling) | ⏳ Planowana |
| **Faza 6** | Obrazy (`stable-diffusion.cpp` / ComfyUI), Wideo (Wan/LTX), Tłumacz multimodalny (`whisper.cpp`) | ⏳ Planowana |
| **Faza 7** | Pamięć (`USER.md` / `MEMORY.md`), Skille (`SKILL.md`), Wtyczki i hybrydowy silnik „Dreaming” | ⏳ Planowana |
| **Faza 8** | Autonomiczni Agenci oraz tablica Kanban | ⏳ Planowana |
| **Faza 9** | Integracje CLI/IDE (OpenCode, Hermes, VS Code, MCP) + Chmury, Poczta i Strony WWW | ⏳ Planowana |
| **Faza 10** | Audyt bezpieczeństwa (Red-Teaming), testy E2E, optymalizacja i wydanie v1.0 | ⏳ Planowana |

---

## Szybki start (środowisko developerskie)

### Wymagania
- **Node.js** `>= 22` oraz **pnpm** `>= 10`
- **Rust** (`rustc` / `cargo`) i wymagania systemowe **Tauri 2** (WebView2 na Windows)

### Polecenia
```bash
pnpm install        # Instalacja zależności monorepo
pnpm build          # Kompilacja shared, engine oraz frontendu desktop
pnpm test           # Uruchomienie testów Vitest (JS/TS) i Cargo (Rust)
pnpm lint           # Sprawdzenie ESLint i Cargo Clippy
pnpm dev            # Uruchomienie aplikacji Tauri 2 wraz z sidecarem TypeScript
```

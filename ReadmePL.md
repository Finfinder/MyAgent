# MyAgent

> **Język:** [English (README.md)](./README.md) | Polski

**MyAgent** to lokalna aplikacja desktopowa typu *local-first* do zarządzania modelami AI oraz autonomicznymi agentami, zbudowana w oparciu o **Tauri 2 (Rust)**, **React 19 / TypeScript** oraz natywne sidecary C++ (`llama.cpp`, `stable-diffusion.cpp`, `whisper.cpp`).

Łączy w sobie lokalne hostowanie modeli, inteligentny router wielu dostawców (w stylu OmniRoute), dwujęzyczny interfejs (**PL / EN**), piaskownicę oraz kontrolowany dostęp do systemu, lokalny hybrydowy **RAG**, tablicę **Kanban** dla agentów, integracje **CLI/IDE** (OpenCode, Hermes, VS Code) oraz system uczenia się, skilli i nocnej konsolidacji pamięci **Dreaming** (synteza **OpenClaw** + **Hermes Agent**).

---

## Zaimplementowano dotychczas (`v0.2.0`)

### Faza 0 i Faza 1 — Fundamenty oraz dwujęzyczny interfejs (`v0.0.1` – `v0.1.0`)
- **Rdzeń Tauri 2 (Rust) i uwierzytelniony Sidecar TS:** Automatyczna inicjalizacja katalogu `~/.myagent/`, lokalna baza SQLite (`WAL`) z migracjami, Process Supervisor z automatycznym restartem oraz lokalny serwer HTTP/WebSocket JSON-RPC 2.0 chroniony 256-bitowym tokenem Bearer.
- **Szkielet UI (Unsloth-style) i `NavRegistry`:** Wszystkie 10 zakładek (*Modele, Chaty, Projekty, Obrazy, Wideo, Tłumacz, RAG, Agenci, Kanban, Ustawienia*), tryb zwinięty (kompaktowy), ukrywanie zakładek, reset układu oraz dynamiczna rejestracja zakładek z wtyczek.
- **Dostępne przeciągane menu boczne (`@dnd-kit`):** Płynne sortowanie zakładek myszą i klawiaturą (A11y) z trwałym zapisem w SQLite oraz zachowaniem ukrytych i wyrejestrowanych zakładek wtyczek.
- **Dwujęzyczność od pierwszego dnia (`PL` / `EN`):** Typowane namespace'y `i18next` z pełną polską pluralizacją (`_one`, `_few`, `_many`), wymuszona reguła ESLint `i18next/no-literal-string`, natychmiastowe przełączanie języka UI oraz osobne ustawienie języka odpowiedzi AI i pamięci.
- **Telemetria sprzętowa na żywo i temperatury:** Nieblokujący monitor w tle w Rust odczytujący CPU %, temperaturę CPU (HWiNFO64 Shared Memory, czujniki OS oraz Windows PDH ACPI), RAM, GPU %, VRAM (64-bit) i temperaturę GPU (`nvidia-smi`) w stopce menu oraz w Ustawieniach sprzętu.
- **Paleta komend (`Ctrl+K`), motywy i sekcje Ustawień:** Natywna modalna paleta komend (`<dialog>` combobox) do szybkiej nawigacji i akcji, ciemny (Unsloth-style) oraz jasny motyw, a także podział Ustawień na sekcje **Ogólne**, **Sprzęt i GPU**, **Bezpieczeństwo** oraz **Diagnostyka i Logi**.

### Faza 2 — Bezpieczeństwo, Szyfrowany Sejf i Piaskownica (`v0.2.0`)
- **Szyfrowany Sejf Poświadczeń (`vault.rs`):** Szyfrowanie AES-256-GCM z wiązaniem AAD bez zapisu plaintextu na dysku dla kluczy API, loginów WWW, poczty, dysków chmurowych oraz SSH/kluczy własnych. Obsługuje OS Keychain/DPAPI (izolowane per `vault_id`), hasło główne Argon2id, opcjonalne odblokowanie biometryczne Windows Hello oraz zerowanie pamięci (`zeroize`).
- **Polityka Zero-Secret-in-Prompt i Secret Scrubber (`scrubber.rs`, `engine/scrubber.ts`):** Wieloprzebiegowa redakcja (`aho-corasick` + regex + detekcja wycieków Base64/URL + bezpieczny strumieniowo `StreamScrubber` + aktywne wycinanie bloków PEM) zachowująca nieprzejrzyste uchwyty `vault://<id>` przy jednoczesnym usuwaniu sekretów z promptów, wyników narzędzi, strumieni terminala oraz notatek HITL. Wspierane przez niezmienną tabelę `audit_logs` chronioną wyzwalaczami SQLite.
- **3-poziomowy Strażnik Plików i Shadow Backup (`fs_guard.rs`):** Oparty o przypięte uchwyty (`cap-std`) mechanizm uprawnień `RO`, `RW-NoDelete` (z automatycznymi kopiami Shadow Backup w `.myagent/trash-history/` i odtwarzaniem jednym kliknięciem) oraz `Full` (z opcjonalnym dwufazowym rekurencyjnym `soft_delete`). Chroni przed wyścigami TOCTOU, ucieczkami przez symlinki/NTFS junctions, obcinaniem plików przez `rename` oraz manipulacją przodków `.myagent` i zagnieżdżonych polityk.
- **Strażnik komend AST (PowerShell / Bash / Cmd), kolejka HITL i NTFS ACL (`command_guard.rs`):** Rekurencyjny lexer i parser AST klasyfikujący ryzyko (`read`, `write`, `network`, `destructive`), wykrywający obfuskację (backticki, backslashe, daszki Cmd), bloki skryptowe PowerShell `{ ... }`, zagnieżdżone powłoki, ścieżki w opcjach, ekspansje powłoki (`$VAR`, `~`, wildcardy) i mutacje poddrzew chronionych polityk. Blokuje usuwanie i niechronione nadpisania pod `RW-NoDelete`, kieruje ryzykowne operacje do kolejki Human-in-the-Loop (`hitl_approvals`) i udostępnia opcjonalną selektywną ochronę Windows NTFS `DENY Delete` (`(OI)(CI)(DE,DC)`).
- **Menedżer Piaskownicy (`sandbox.rs`):** Automatyczna detekcja Docker Engine, Podman, WSL2 oraz natywnej izolacji Windows (zero-config).
  - **Tryb kontenerowy (Docker / Podman):** Efemeryczne, utwardzone kontenery (`--cap-drop=ALL`, `--read-only`, `--security-opt=no-new-privileges`, limity CPU/RAM/PID, przełącznik `--network none`, walidowane względem polityk montowania `:ro`/`:rw`, wymuszone `rm -f` po timeoutcie).
  - **Tryb natywny Windows (Zero-Config):** Profil **Windows AppContainer** i SID per uruchomienie + izolowany katalog roboczy scratch + oczyszczone zmienne środowiskowe + **Windows Job Objects** (limit pamięci, twardy limit CPU, limit procesów, `KILL_ON_JOB_CLOSE`) + kontrola uprawnień sieciowych na poziomie jądra.
- **Pokrycie testami automatycznymi:** Testy Rust wraz z natywnymi testami izolacji jądra Windows (`30` testów), zestawy Vitest (`35` testów) oraz testy UI E2E Playwright w Chromium (`12` testów).

---

## Planowane możliwości (kolejne fazy)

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
apps/desktop/          # Tauri 2 (Rdzeń Rust: SQLite WAL, Sejf, Scrubber, FS Guard, AST Command Guard, Sandbox, Telemetria) + UI React 19 + E2E Playwright
packages/engine/       # Sidecar orkiestracji TypeScript (uwierzytelnione HTTP/WS JSON-RPC 2.0 + Prompt/Output Scrubber)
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
| **Faza 2** | Szyfrowany Sejf Poświadczeń, Secret Scrubber, 3-poziomowy FS Guard, Strażnik komend AST + HITL, Piaskownica | ✅ Ukończono |
| **Faza 3** | Zakładka „Modele” (`llama.cpp` + Hugging Face) oraz bramka wielodostawcowa (OmniRoute) | 🔜 Następna |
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
pnpm typecheck      # Weryfikacja typów TypeScript we wszystkich pakietach
pnpm test           # Uruchomienie testów Vitest (JS/TS) i Cargo (Rust)
pnpm test:e2e       # Uruchomienie testów UI E2E Playwright (Chromium)
pnpm lint           # Sprawdzenie ESLint i Cargo Clippy
pnpm dev            # Uruchomienie aplikacji Tauri 2 wraz z sidecarem TypeScript
```

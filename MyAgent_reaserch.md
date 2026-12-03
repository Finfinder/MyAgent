# MyAgent — Badanie Technologiczne i Analiza Architektury (`MyAgent_reaserch.md`)

> **Cel dokumentu:** Kompleksowa analiza dostępnych technologii, architektur, protokołów i wzorców projektowych dla aplikacji desktopowej **MyAgent** — lokalnego centrum zarządzania modelami AI, mediami, bazami wiedzy (RAG) oraz autonomicznymi, uczącymi się agentami z tablicą Kanban.
> **Data opracowania:** Grudzień 2026

---

## 1. Wizja aplikacji i analiza punktów odniesienia

**MyAgent** łączy najlepsze cechy pięciu sprawdzonych ekosystemów z 2025–2026 roku w jedną spójną, dwujęzyczną (**PL / EN**) aplikację desktopową typu _local-first_:

| Projekt referencyjny                               | Co adaptujemy do MyAgent                                                                                                                                                                                                                                                                   | Czego świadomie nie przenosimy (na start)                                                                                          |
| :------------------------------------------------- | :----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | :--------------------------------------------------------------------------------------------------------------------------------- |
| **Unsloth Desktop / Studio** (`unslothai/unsloth`) | Układ bocznego menu, zarządzanie lokalnymi modelami GGUF z Hugging Face przez `llama.cpp` (`llama-server`), zakładki Chaty, Projekty, Obrazy, Wideo, Tłumacz, prompt caching, sandboxowane uruchamianie kodu.                                                                              | Moduł fine-tuningu / treningu modeli (architektura pluginowa pozwoli dodać go w przyszłości jako opcjonalny moduł).                |
| **OmniRoute** (`cheaper-inference/OmniRoute`)      | Lokalna bramka API kompatybilna z OpenAI (`/v1/*`), obsługa setek dostawców chmurowych, subskrypcji i kont, inteligentny fallback (_Lokalny → Subskrypcja → API Key → Tani → Darmowy_), rotacja kont, kompresja tokenów, zasilanie zewnętrznych CLI i IDE.                                 | Zależność od ciężkiego Electrona jako głównej powłoki (zastępujemy lżejszym rdzeniem Tauri 2).                                     |
| **OpenCode** (`opencode-ai/opencode`)              | Integracja z zewnętrznymi agentami CLI/IDE poprzez otwarty protokół **ACP** (_Agent Client Protocol_, JSON-RPC 2.0 po `stdio`), tryb serwerowy (`opencode serve`) oraz dwukierunkowe **MCP**.                                                                                              | Interfejs wyłącznie terminalowy (TUI) — w MyAgent CLI działa jako sterowalny silnik podpięty pod UI i Kanban.                      |
| **Hermes Agent** (`NousResearch/hermes-agent`)     | Lekki rdzeń + modularne wtyczki (`plugins/`) i umiejętności (`skills/*/SKILL.md` w standardzie `agentskills.io` z lazy-loadingiem), rozdzielenie pamięci na `USER.md` i `MEMORY.md` z twardym budżetem znaków chroniącym prompt cache, auto-tworzenie skilli, ekosystem `hermes-dreaming`. | Brak graficznego zarządzania modelami lokalnymi, Kanbanu i multimediów.                                                            |
| **OpenClaw** (`memory-core` Dreaming)              | Trzyetapowa konsolidacja pamięci **Light → REM → Deep**, 6-czynnikowy scoring matematyczny, twarde bramki promocji (`minScore`, `minRecallCount`, `minUniqueQueries`), kwarantanna niezaufanych źródeł, dziennik `DREAMS.md`, harmonogram cron (`0 3 * * *`).                              | Ślepy auto-zapis bez opcjonalnego przeglądu przez użytkownika (wzbogacamy go o tryb Staging/Review z `asimons81/hermes-dreaming`). |

---

## 2. Architektura aplikacji desktopowej — porównanie stosów technologicznych

Ponieważ MyAgent ma uruchamiać lokalne modele LLM, obrazy i wideo (gdzie każdy gigabajt RAM i VRAM ma krytyczne znaczenie), wybór powłoki desktopowej i backendu jest decyzją kluczową.

### 2.1. Powłoka desktopowa: Tauri 2 vs Electron vs Python WebUI

| Kryterium                    | **Tauri 2 (Rust + WebView2/WebKit)** _(Rekomendowane)_                                               | **Electron (Chromium + Node.js)**                                  | **Python + FastAPI + Browser UI**                                                               |
| :--------------------------- | :--------------------------------------------------------------------------------------------------- | :----------------------------------------------------------------- | :---------------------------------------------------------------------------------------------- |
| **Zużycie RAM (idle)**       | **~35–50 MB**                                                                                        | ~600 MB – 1,2 GB                                                   | ~150–300 MB + przeglądarka                                                                      |
| **Rozmiar instalatora**      | **~15–40 MB** (bez wag modeli)                                                                       | ~150–250 MB+                                                       | Wymaga środowiska Python lub ciężkiego bundla                                                   |
| **Bezpieczeństwo OS / Sejf** | Natywny dostęp do **Windows DPAPI / Credential Manager**, ACL NTFS, Job Objects, AppContainer w Rust | Przez natywne dodatki C++ (`keytar`, `node-gyp`), słabsza izolacja | Słaba integracja natywna z pulpitem Windows (brak okien systemowych, tray, natywnych uprawnień) |
| **Zarządzanie procesami AI** | Natywny wzorzec **Sidecar** (`llama-server`, `sd-server`, runtime agentów), świetny nadzór procesów  | `child_process` w Node.js — działa dobrze, wyższy narzut           | `subprocess` w Pythonie — problemy z pakowaniem na Windows                                      |
| **Spójność renderowania**    | Na Windows korzysta z nowoczesnego Edge **WebView2** (Chromium)                                      | Własny Chromium — 100% deterministyczny                            | Zależna od przeglądarki użytkownika                                                             |

**Rekomendacja:** **Tauri 2 (Rust)** jako rdzeń desktopowy i warstwa bezpieczeństwa + **React 19 + TypeScript + Vite + Tailwind CSS v4 + shadcn/ui** jako frontend. Na Windows WebView2 bazuje na Chromium, więc otrzymujemy nowoczesny silnik renderowania przy **15-krotnie mniejszym zużyciu pamięci RAM** niż Electron.

### 2.2. Backend i warstwa orkiestracji: Czysty Rust vs Rust + TypeScript vs Rust + Python

| Podejście                                                                                                                                                              | Zalety                                                                                                                                                                                                                                                                                                                                  | Wady                                                                                                                                              | Ocena                                      |
| :--------------------------------------------------------------------------------------------------------------------------------------------------------------------- | :-------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | :------------------------------------------------------------------------------------------------------------------------------------------------ | :----------------------------------------- |
| **A. Tauri 2 (Rust Core) + Sidecar TypeScript/Node.js (Agent/Router/MCP/Playwright) + Natywne sidecary C++ (`llama.cpp`, `sd.cpp`) + Opcjonalny worker Python (`uv`)** | Rust pilnuje bezpieczeństwa OS, sejfu, FS Proxy, VRAM i procesów; TypeScript daje najlepszy ekosystem MCP, ACP, Playwright, IMAP/SMTP, OAuth, providerów LLM (wzorzec OmniRoute); C++ daje maksymalną wydajność lokalnej inferencji bez Pythona; Python uruchamiany jest wyłącznie na żądanie (np. Docling, ComfyUI, przyszły trening). | Dwa języki w repozytorium (Rust + TS) — wymaga dobrze zdefiniowanego kontraktu IPC/HTTP+JSON-RPC.                                                 | **Najlepsze rozwiązanie (Rekomendowane)**  |
| **B. Tauri 2 (Rust) + Sidecar Python (FastAPI)**                                                                                                                       | Bogaty ekosystem ML/RAG w Pythonie (Docling, LangGraph, diffusers).                                                                                                                                                                                                                                                                     | Ciężkie pakowanie na Windows (PyInstaller/uv), gorsza integracja z narzędziami MCP/TS i OmniRoute, wolniejszy start.                              | Dobre jako opcjonalny worker w podejściu A |
| **C. Czysty Rust (wszystko w jednym binarium)**                                                                                                                        | Najmniejszy narzut, jeden język.                                                                                                                                                                                                                                                                                                        | Brak dojrzałego Playwrighta w Rust, znacznie wolniejsze pisanie adapterów dla setek dostawców AI, IMAP/Graph/OneDrive i ekosystemu wtyczek JS/TS. | Zbyt wysoki koszt wdrożenia i utrzymania   |

### 2.3. Diagram architektury docelowej

```mermaid
flowchart TB
    subgraph UI["Frontend UI (React 19 + TypeScript + Tailwind + @dnd-kit + i18next PL/EN)"]
        Sidebar["Konfigurowalne Menu Boczne (Drag & Drop)"]
        Views["Modele | Chaty | Projekty | Obrazy | Wideo | Tłumacz | RAG | Agenci | Kanban | Ustawienia"]
    end

    subgraph RustCore["Tauri 2 Core (Rust — Bezpieczeństwo i System)"]
        Vault["Credential Vault (Windows DPAPI / Keychain + SQLCipher)"]
        FSGuard["Policy & FS Guard (RO / RW-NoDelete / Full + NTFS ACL + Snapshots)"]
        SandboxMgr["Sandbox Manager (Docker / WSL2 / AppContainer / Job Objects)"]
        ProcSup["Process Supervisor & GPU/VRAM Manager"]
        DB["SQLite (Metadane, Chaty, Kanban, Audyt)"]
    end

    subgraph Engine["Orchestrator Sidecar (Node.js / TypeScript)"]
        Router["OmniRoute-style AI Gateway (localhost:PORT/v1)"]
        AgentCore["Agent Runtime & Kanban Scheduler"]
        Memory["Memory & Hybrid Dreaming Engine (OpenClaw + Hermes)"]
        Skills["Skills Loader (SKILL.md) & Plugin Host"]
        Integrations["Connectors: MCP, ACP, OneDrive/GDrive, IMAP/SMTP, Playwright"]
        RAG["RAG Engine (LanceDB / SQLite-vec + Hybrid BM25 + Rerank)"]
    end

    subgraph LocalAI["Natywne Sidecary AI (C/C++ GGML — Zero Python)"]
        Llama["llama-server (LLM + Embeddings + Reranker)"]
        SDCpp["sd-server (FLUX / Wan / LTX-Video GGUF)"]
        Whisper["whisper.cpp (Audio / Napisy)"]
    end

    subgraph OptionalExt["Opcjonalne Narzędzia Zewnętrzne"]
        CLI_IDE["OpenCode (ACP/Serve) | Hermes | VS Code | Claude/Gemini CLI"]
        PyWorker["Opcjonalny Worker Python (uv): Docling / ComfyUI / Przyszły Trening"]
        Cloud["Dostawcy Chmurowi (OpenAI, Anthropic, Gemini, OpenRouter, itp.)"]
    end

    UI <-->|Tauri IPC / SSE| RustCore
    RustCore <-->|Local RPC + Auth Token| Engine
    ProcSup --> LocalAI
    Router --> Llama
    Router --> Cloud
    Router <--> CLI_IDE
    AgentCore --> FSGuard
    AgentCore --> SandboxMgr
    AgentCore --> Memory
    AgentCore --> Skills
    AgentCore --> Integrations
    Integrations <--> Vault
    Integrations <--> CLI_IDE
    RAG --> PyWorker
    Engine --> SDCpp
    Engine --> Whisper
```

---

## 3. Interfejs użytkownika, Menu Drag-and-Drop i Dwujęzyczność (PL / EN)

### 3.1. Układ wzorowany na Unsloth Desktop i przeciągane menu boczne

- **10 domyślnych sekcji w lewym pasku nawigacji:**
  1. **Modele** (_Models_)
  2. **Chaty** (_Chats_)
  3. **Projekty** (_Projects_)
  4. **Obrazy** (_Images_)
  5. **Wideo** (_Video_)
  6. **Tłumacz** (_Translator_)
  7. **RAG** (_Knowledge Base / RAG_)
  8. **Agenci** (_Agents_)
  9. **Kanban** (_Kanban_)
  10. **Ustawienia** (_Settings_)
- **Biblioteka Drag-and-Drop:** **`@dnd-kit/core` + `@dnd-kit/sortable`** — najlepszy standard dla Reacta (wspiera klawiaturę/dostępność A11y, płynne animacje bez mutowania DOM, zero zależności od starego HTML5 DnD, działa bezbłędnie w WebView2).
- **Dodatkowe udogodnienia UX:**
  - Zapis kolejności zakładek w lokalnej bazie SQLite (`user_preferences.sidebar_order`), z opcją ukrywania rzadko używanych pozycji, przypinania separatorów oraz przyciskiem „Przywróć domyślny układ”.
  - Architektura rejestru zakładek (`NavRegistry`), dzięki której wtyczki (lub w przyszłości moduł „Trening”) mogą dynamicznie rejestrować własne pozycje w menu.
  - Zwijany pasek (tryb ikonowy), paleta komend (`Ctrl+K`) i wskaźnik zasobów (CPU / RAM / VRAM / aktywne modele) w stopce menu.

### 3.2. Dwujęzyczność od pierwszego dnia (Polski i Angielski)

- **Rozwiązanie:** **`i18next` + `react-i18next`** z typowaniem TypeScript (`i18next.d.ts`) i podziałem słowników na przestrzenie nazw (`common.json`, `models.json`, `agents.json`, `kanban.json`, `memory.json`, `settings.json`, `errors.json`).
- **Zasady wdrożenia:**
  - Zakaz wpisywania surowych napisów w komponentach (wymuszone regułą ESLint `i18next/no-literal-string`).
  - Pełna obsługa polskich form odmiany liczebników (`_one`, `_few`, `_many` wg CLDR w `i18next`).
  - Natychmiastowe przełączanie języka bez przeładowywania aplikacji oraz oddzielne ustawienie: _Język interfejsu_ vs _Domyślny język odpowiedzi agentów i plików pamięci_.

---

## 4. Zakładka „Modele” — Lokalny `llama.cpp` + Bramka w stylu OmniRoute

### 4.1. Zarządzanie lokalnymi modelami z Hugging Face (`llama.cpp`)

Wzorem **Unsloth Desktop**, MyAgent nie wymaga od użytkownika instalowania Pythona ani Ollama:

1. **Wyszukiwarka Hugging Face Hub API:** przeszukiwanie repozytoriów GGUF (filtrowanie po architekturze, tagach `unsloth`, `gguf`, obsłudze `tools`/`vision`/`reasoning`, rozmiarze i kwantyzacji `Q4_K_M`, `Q5_K_M`, `Q6_K`, `Q8_0`, `IQ4_XS`).
2. **Kalkulator kompatybilności sprzętowej:** automatyczne wykrywanie GPU (NVIDIA CUDA przez NVML, AMD ROCm/Vulkan, Intel Arc Vulkan, Apple Metal) oraz wolnego RAM/VRAM i oznaczanie każdej kwantyzacji etykietą (_Zmieści się w VRAM_ / _Częściowy offload_ / _Tylko CPU_ / _Za duży_).
3. **Menedżer pobierania:** równoległe pobieranie plików wieloczęściowych (`split GGUF`), wznawianie po przerwaniu (`HTTP Range`), weryfikacja sum kontrolnych SHA-256, obsługa tokenu `HF_TOKEN` (z sejfu) dla modeli gated (np. Llama/Gemma).
4. **Zarządzanie binarkami `llama.cpp`:** automatyczne pobieranie zoptymalizowanych wydań `llama-server` dla wykrytego backendu (`CUDA`, `Vulkan`, `ROCm`, `CPU`) i ich aktualizacja z poziomu UI.
5. **Kontrola instancji:** uruchamianie jednego lub wielu serwerów `llama-server` (np. główny model LLM + lekki model Embedding dla RAG), kontrola `ctx-size`, `n-gpu-layers`, `flash-attn`, KV-cache quantization (`q8_0`/`q4_0`), prompt caching, podgląd logów i telemetrii `tok/s`.

### 4.2. Dostawcy chmurowi, IDE i CLI (Architektura wzorowana na OmniRoute)

W tej samej zakładce użytkownik zarządza zewnętrznymi dostawcami oraz wbudowanym **Lokalnym Routerem AI (`http://127.0.0.1:<port>/v1`)**:

- **Dostawcy chmurowi:** OpenAI, Anthropic, Google Gemini, DeepSeek, Mistral, Groq, OpenRouter, xAI, Ollama/LM Studio (zdalne) oraz dowolny własny endpoint kompatybilny z OpenAI/Anthropic.
- **Wielokontowość i subskrypcje:** obsługa wielu kluczy API lub profili kont dla jednego dostawcy z rotacją round-robin lub kolejkowaniem wg pozostałego limitu.
- **Profile routingu i inteligentny Fallback (OmniRoute pattern):**
  - Użytkownik definiuje wirtualne aliasy modeli (np. `myagent/smart-coding`, `myagent/fast-cheap`, `myagent/private-local`).
  - Każdemu aliasowi przypisuje łańcuch fallbackowy, np.: `Lokalny Qwen3-32B (llama.cpp) → Claude Sonnet (API/Sub) → Gemini Pro → Darmowy tier OpenRouter`.
  - Automatyczne przełączanie przy błędach `429 Rate Limit`, `5xx`, przekroczeniu budżetu dziennego lub niedostępności sieci.
- **Optymalizacja kosztów i tokenów:** licznik tokenów i estymacja kosztów w czasie rzeczywistym, opcjonalna kompresja kontekstu/wyników narzędzi oraz pamięć podręczna odpowiedzi.
- **Udostępnianie do CLI i IDE:** generowanie gotowych konfiguracji jednym kliknięciem dla **OpenCode**, **Hermes**, **VS Code (Continue/Cline/Copilot Custom Endpoint)**, **Claude Code**, **Codex CLI**, **Gemini CLI**, **Cursor** — wszystkie wskazują na lokalny endpoint MyAgent z indywidualnymi kluczami dostępowymi i podglądem ruchu.

---

## 5. Chaty, Projekty, Obrazy, Wideo i Tłumacz (Moduły wzorowane na Unsloth Desktop)

### 5.1. Chaty (_Chats_)

- Wielowątkowy interfejs z obsługą gałęzi rozmowy (branching), regeneracji, porównywania odpowiedzi dwóch modeli (Arena/Split view), renderowania bloków rozumowania (`<think>`), Markdown/LaTeX/Mermaid i podglądu kodu.
- Pasek narzędzi kontekstu: szybkie przełączanie modelu/profilu routingu, podpinanie kolekcji **RAG**, włączanie wyszukiwania w sieci, wybór trybu wykonania (**Piaskownica** vs **Dostęp do systemu** wg przypisanego profilu uprawnień) oraz podgląd aktywnej pamięci (`USER.md` / `MEMORY.md`) i skilli.

### 5.2. Projekty (_Projects_)

- Izolowane przestrzenie robocze grupujące: powiązane chaty, zmapowane lokalne foldery z przypisanym poziomem uprawnień, dedykowane kolekcje RAG, instrukcje projektowe (`PROJECT.md`), domyślnych agentów, tablicę zadań oraz lokalny wycinek pamięci projektu.

### 5.3. Obrazy i Wideo (_Images_ & _Video_)

| Silnik generatywny                       | Obsługiwane modele (2026)                                                                 | Zalety                                                                                          | Rola w MyAgent                                                                                       |
| :--------------------------------------- | :---------------------------------------------------------------------------------------- | :---------------------------------------------------------------------------------------------- | :--------------------------------------------------------------------------------------------------- |
| **`stable-diffusion.cpp` (`sd-server`)** | FLUX (1/2/3 Klein), Qwen-Image, SDXL, **Wan 2.1/2.2**, **LTX-Video** (GGUF + Safetensors) | Czysty C/C++ (GGML), **zero Pythona**, natywne GGUF, API zgodne z OpenAI, CUDA/Vulkan/Metal/CPU | **Domyślny wbudowany silnik lokalny** (taki sam model dystrybucji jak `llama.cpp`)                   |
| **ComfyUI (API WebSocket/HTTP)**         | Pełny ekosystem node-graph, ControlNet, LoRA, upscalery, audio-video sync                 | Największa elastyczność zaawansowanych workflowów JSON                                          | **Opcjonalny silnik zaawansowany** (podpinany, jeśli użytkownik ma ComfyUI lub instaluje przez `uv`) |
| **Cloud Media APIs**                     | OpenAI Image, Google Imagen / Veo, Fal.ai, Replicate, Runway                              | Brak obciążenia lokalnego GPU, najwyższa jakość wideo                                           | **Uzupełnienie chmurowe** przez ten sam interfejs UI                                                 |

**Kluczowe rozwiązanie architektoniczne — Menedżer Budżetu VRAM (VRAM Orchestrator):**
Uruchomienie lokalnego LLM (np. 10 GB VRAM) i modelu wideo Wan/FLUX (12 GB VRAM) jednocześnie na karcie 16 GB spowoduje błąd OOM. Rustowy `Process Supervisor` wprowadza **kolejkę zadań GPU** z automatycznym zrzucaniem nieużywanych modeli LLM (`unload`), uruchamianiem generacji obrazu/wideo i opcjonalnym przywracaniem LLM po zakończeniu generacji.

### 5.4. Tłumacz (_Translator_)

Wzorem najnowszych funkcji Unsloth Desktop, moduł obejmuje 4 tryby pracy:

1. **Tłumacz tekstów:** dwukolumnowy widok, wykrywanie języka, wybór rejestru (formalny, techniczny, potoczny), glosariusze terminologii (spójne tłumaczenie nazw własnych i terminów IT).
2. **Tłumacz dokumentów:** wsadowe tłumaczenie PDF, DOCX, Markdown, HTML, JSON/i18n z zachowaniem struktury formatowania.
3. **Tłumacz audio i napisów (SRT/VTT):** transkrypcja lokalna przez **`whisper.cpp`** (sidecar C++) + tłumaczenie z zachowaniem znaczników czasu i długości linii.
4. **Tłumacz obrazów (OCR + Overlay):** wykrywanie tekstu (lokalny model VLM przez `llama.cpp` np. Qwen-VL / PaddleOCR / Tesseract), tłumaczenie i nakładanie przetłumaczonego tekstu na obraz (inpainting tła + renderowanie warstwy tekstu).

---

## 6. Moduł RAG — Lokalna Baza Wiedzy

### 6.1. Porównanie baz wektorowych dla aplikacji desktopowej

| Baza danych                        | Wyszukiwanie ANN      | Hybrid Search (Vector + BM25)            | Skalowanie                        | Łatwość dystrybucji                         | Werdykt                                               |
| :--------------------------------- | :-------------------- | :--------------------------------------- | :-------------------------------- | :------------------------------------------ | :---------------------------------------------------- |
| **LanceDB (Embedded)**             | Tak (IVF-PQ, dyskowe) | **Natywny** (Tantivy FTS + Vector + RRF) | Setki tysięcy dokumentów          | In-process (Arrow/Rust/Node), zero serwerów | **Rekomendowana jako główny silnik RAG**              |
| **SQLite + `sqlite-vec` + `FTS5`** | Nie (brute-force)     | Ręczne łączenie SQL                      | Świetna do ~10–50 tys. fragmentów | Minimalistyczna, jeden plik `.db`           | **Idealna dla pamięci krótkoterminowej/Recall Store** |
| **Qdrant (Local mode)**            | Tak (HNSW)            | Natywny (Dense + Sparse)                 | Bardzo wysokie                    | Cięższy binarnie (klient-serwer lokalny)    | Opcja dla zaawansowanych (zewnętrzny serwer)          |

### 6.2. Pipeline przetwarzania i wyszukiwania (State-of-the-Art 2026)

1. **Ekstrakcja dokumentów (dwupoziomowa):**
   - _Poziom 1 (Natywny, szybki, bez Pythona):_ PDF (`pdfium`/`unpdf`), DOCX/XLSX/PPTX, Markdown, kod źródłowy (AST-aware chunking przez `tree-sitter`), strony WWW (Readability → Markdown).
   - _Poziom 2 (Wysoka precyzja layoutu/tabel/OCR):_ opcjonalny worker **IBM Docling** (zarządzany automatycznie przez `uv`) dla złożonych wielokolumnowych PDF-ów i skanów.
2. **Embeddingi i Reranking:**
   - Lokalne modele przez dedykowany lekki proces `llama-server --embedding` (np. `BGE-M3` — świetny dla języka **polskiego i angielskiego**! lub `nomic-embed-text` / `Qwen3-Embedding`) oraz opcjonalny **Cross-Encoder Reranker** (`bge-reranker-v2-m3`) lub chmurowe API embeddingów.
3. **Hybrid Retrieval:** połączenie wyszukiwania semantycznego (LanceDB Vector) z leksykalnym (Tantivy BM25) poprzez _Reciprocal Rank Fusion (RRF)_ + reranking.
4. **Zarządzanie w UI:** kolekcje tematyczne, automatyczna synchronizacja (File Watcher) wskazanych folderów, podgląd podzielonych fragmentów (chunks), testowanie zapytań (Retrieval Debugger) oraz klikalne cytowania źródeł w Chatach i u Agentów.

---

## 7. Agenci, Tablica Kanban i Integracje z CLI / IDE

### 7.1. Moduł „Agenci”

Każdy agent jest definiowany deklaratywnie (JSON/YAML + katalog roboczy w `~/.myagent/agents/<id>/`) i konfigurowany w kreatorze UI:

- **Tożsamość i rola:** nazwa, awatar, instrukcja systemowa, specjalizacja (np. _Programista_, _Researcher_, _Asystent Poczty_, _Tester QA_).
- **Model i budżet:** wybór modelu lub profilu routingu (OmniRoute), limit kroków, limit kosztów/tokenów na zadanie, timeout.
- **Kompetencje:** podpięte kolekcje RAG, wybrane **Skille (`SKILL.md`)**, **Wtyczki**, serwery **MCP** oraz zewnętrzne narzędzia CLI/IDE.
- **Profil bezpieczeństwa:** wybór trybu (**Piaskownica** vs **System**), dozwolone foldery z uprawnieniami (`RO` / `RW-NoDelete` / `Full`), dostęp do powłoki, poczty, chmury i stron logowanych, lista akcji wymagających zatwierdzenia przez człowieka (**Human-in-the-Loop**).
- **Zakres pamięci:** wspólna pamięć użytkownika (`USER.md` + globalne `MEMORY.md`) oraz/lub prywatna pamięć agenta/projektu.

### 7.2. Tablica Kanban dla Agentów

- **Kolumny (konfigurowalne):** `Backlog` → `Do zrobienia (To Do)` → `W trakcie (In Progress)` → `Wymaga akceptacji (Waiting Approval)` → `Do przeglądu (Review)` → `Zakończone (Done)`.
- **Mechanizm działania:**
  - Przeciągnięcie karty do `Do zrobienia` (lub uruchomienie wyzwalaczem: harmonogram cron / obserwator plików / przychodzący e-mail) przydziela zadanie do kolejki przypisanego agenta.
  - Karta posiada: opis, kryteria akceptacji, załączniki, powiązany Projekt, priorytet, zależności między zadaniami (_Zadanie B czeka na zakończenie Zadania A_), możliwość przypisania **zespołu agentów** (np. _Planer → Koder w OpenCode → Recenzent_).
  - **Wgląd na żywo:** otwarcie karty pokazuje strumień myśli/kroków, wywołania narzędzi, wygenerowane artefakty i diffy kodu, zużyte tokeny oraz przyciski _Wstrzymaj / Przejmij kontrolę / Zatwierdź akcję / Odrzuć z komentarzem_.

### 7.3. Współpraca z CLI i IDE (OpenCode, Hermes, VS Code i inne)

Zamiast wyważać otwarte drzwi, MyAgent integruje się z zainstalowanymi narzędziami deweloperskimi w **dwóch kierunkach**:

| Narzędzie                                                     | Mechanizm integracji (MyAgent steruje narzędziem)                                                                                                                                                                                                                 | Mechanizm odwrotny (Narzędzie korzysta z MyAgent)                                                                                                      |
| :------------------------------------------------------------ | :---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | :----------------------------------------------------------------------------------------------------------------------------------------------------- |
| **OpenCode**                                                  | 1) Natywny protokół **ACP** (`opencode acp`, JSON-RPC 2.0 po `stdio`) — sesje, prompty, żądania uprawnień przekazywane do UI MyAgent.<br>2) REST/SSE API przez `opencode serve` (dla zadań w tle na tablicy Kanban).                                              | OpenCode skonfigurowany na lokalny endpoint routera MyAgent (`http://127.0.0.1:<port>/v1`) + serwer MCP MyAgent (dostęp do RAG i pamięci `MEMORY.md`). |
| **Hermes Agent**                                              | Wywoływanie zadań przez CLI/Gateway Hermes + wspólny standard plików `SKILL.md`, `USER.md`, `MEMORY.md` oraz dwukierunkowy import/eksport skilli i wtyczek.                                                                                                       | Hermes korzysta z lokalnych modeli i routera MyAgent jako dostawcy LLM oraz współdzieli katalog pamięci (opcjonalnie).                                 |
| **VS Code**                                                   | 1) Wykrywanie `code` CLI, otwieranie projektów/diffów bezpośrednio w VS Code.<br>2) Lekka wtyczka **MyAgent VS Code Bridge** (lokalny WebSocket/MCP) udostępniająca agentom otwarte pliki, diagnostykę LSP (błędy kompilacji/lintera), terminal i edycję buforów. | Rozszerzenia VS Code (Cline, Continue, Copilot BYOK) podłączone do routera MyAgent i serwera MCP MyAgent.                                              |
| **Inne (Claude Code, Gemini CLI, Codex CLI, Zed, JetBrains)** | Wykrywanie binarek w `PATH` (panel w Ustawieniach), adaptery ACP lub kontrolowany PTY (`node-pty` / `portable-pty` w Rust) z parserem zdarzeń.                                                                                                                    | Zasilanie przez bramkę OmniRoute w MyAgent (z zarządzaniem kluczami i fallbackiem).                                                                    |

---

## 8. Bezpieczeństwo: Piaskownica, Dostęp do Systemu, Usługi i Sejf Poświadczeń

Jest to najbardziej krytyczny obszar aplikacji agentowej — błędna implementacja w tym miejscu grozi utratą plików lub wyciekiem haseł.

### 8.1. Tryb Piaskownicy (Sandbox) vs Tryb Systemowy

| Warstwa izolacji                             | Jak działa na Windows (i cross-platform)                                                                                                                      | Zalety / Ograniczenia                                                                 | Zastosowanie w MyAgent                                                             |
| :------------------------------------------- | :------------------------------------------------------------------------------------------------------------------------------------------------------------ | :------------------------------------------------------------------------------------ | :--------------------------------------------------------------------------------- |
| **1. Docker / Podman (Kontener)**            | Uruchamia komendy i skrypty agenta w izolowanym kontenerze (np. obraz Alpine/Ubuntu/Python/Node) z podmontowanym wyłącznie folderem roboczym (`ro` lub `rw`). | Najsilniejsza izolacja sieci, CPU, RAM i FS. Wymaga Docker Desktop / Podman lub WSL2. | **Preferowany Sandbox dla kodu i zadań autonomicznych** (automatycznie wykrywany). |
| **2. Natywny Sandbox Windows (bez Dockera)** | **Windows AppContainer + Job Objects** (limity CPU/RAM/procesów) + dedykowany folder scratch + brak domyślnego dostępu do sieci/dysków.                       | Działa od razu po instalacji bez Dockera!                                             | **Domyślny lekki Sandbox Zero-Config** na Windows.                                 |
| **3. Tryb Systemowy (Host z Policy Engine)** | Bezpośredni dostęp do PowerShell/Terminala i wybranych dysków/folderów, lecz **każda operacja przechodzi przez Rustowy Policy & FS Guard**.                   | Pełna moc automatyzacji na komputerze użytkownika przy zachowaniu ścisłych granic.    | Aktywowany jawnie per Chat lub per Agent.                                          |

### 8.2. Jak naprawdę wymusić 3 poziomy uprawnień plików (`RO`, `RW bez usuwania`, `Full`)?

> **Kluczowa uwaga z analizy bezpieczeństwa:** Samo sprawdzanie ścieżek w narzędziach plikowych agenta (`read_file`, `write_file`) **nie wystarczy**, jeśli agent ma jednocześnie dostęp do PowerShella lub Terminala — bo wtedy może wykonać `Remove-Item` lub `rm -rf` z pominięciem aplikacji!

Dlatego w MyAgent rekomendujemy **trójwarstwową ochronę (Defense-in-Depth)**:

1. **Warstwa 1 — Mediowany FS Tool Proxy (Rust):**
   - Kanonikalizacja ścieżek (`dunce::canonicalize`), ochrona przed symlink-escape i path traversal (`../`).
   - Dla katalogu w trybie **Read-Only (`RO`)**: dozwolone wyłącznie `list`, `stat`, `read`, `search`.
   - Dla katalogu w trybie **Read + Write bez usuwania (`RW-NoDelete`)**: dozwolone `read`, `create`, `write`, `mkdir`; **twardo zablokowane** `delete`, `rmdir`, `rename` poza dozwolony katalog oraz nadpisanie pustym plikiem (truncate-to-zero). Dodatkowo **automatyczny Shadow Backup** (kopia wersji pliku przed każdą modyfikacją w `.myagent/trash-history/`, co chroni przed przypadkowym zniszczeniem treści!).
   - Dla katalogu w trybie **Full Access (`Full`)**: pełny zestaw operacji w obrębie dozwolonego drzewa + opcjonalne przenoszenie usuwanych plików do Kosza systemowego (Recycle Bin) zamiast trwałego `unlink`.
2. **Warstwa 2 — Ochrona powłoki PowerShell / Terminal:**
   - Jeśli agent ma `RW-NoDelete` lub `RO`, a włączono mu terminal:
     - **Option A (Zalecana):** Wykonywanie powłoki przez ograniczone środowisko (**Constrained Language Mode** w PowerShell + AST parser komend blokujący `Remove-Item`, `del`, `rd`, `Clear-Content`, `Format-Volume`, `git clean -fd`, redirecty `>` nadpisujące istniejące pliki bez zatwierdzenia) + **obowiązkowy krok Human-in-the-Loop** dla komend podwyższonego ryzyka.
     - **Option B (Twarde wymuszenie OS na Windows):** Dla wyznaczonych folderów roboczych opcjonalne uruchomienie procesu dziecka na dedykowanym tokenie/koncie o ograniczonych uprawnieniach NTFS z jawną regułą **`DENY Delete` i `DENY Delete Subfolders and Files`** (NTFS ACL obsługuje to natywnie!).
3. **Warstwa 3 — Niezmienny dziennik audytu:** każda operacja plikowa i komenda shell trafia do bazy SQLite (kto, kiedy, jaki argument, kod wyjścia, hash przed/po).

### 8.3. Bezpieczne przechowywanie poświadczeń (Credential Vault)

Użytkownik ma konfigurować dostępy do kluczy API, chmur, poczty (SMTP/IMAP/OAuth) oraz stron WWW wymagających logowania. Zasady bezpieczeństwa:

- **Zero haseł w plikach JSON/YAML/ENV.**
- **Architektura dwuwarstwowego sejfu (Rust):**
  - Klucz główny (Master Encryption Key — MEK) generowany kryptograficznie i przechowywany w natywnym sejfie systemu operacyjnego (**Windows Credential Manager** chroniony przez **DPAPI**, macOS Keychain, Linux Secret Service via crate `keyring`), z opcjonalnym dodatkowym zabezpieczeniem hasłem głównym (**Argon2id**) lub biometrią **Windows Hello** (`Windows.Security.Credentials.UI.UserConsentVerifier`).
  - Wszystkie sekrety, tokeny OAuth, ciasteczka sesyjne i dane logowania stron WWW szyfrowane algorytmem **AES-256-GCM / XChaCha20-Poly1305** w lokalnej szyfrowanej bazie (**SQLCipher**).
- **Zasada „Zero-Secret-in-Prompt” (Krytyczne dla bezpieczeństwa LLM!):**
  - Model LLM **NIGDY** nie otrzymuje prawdziwego hasła, tokenu OAuth ani klucza API w prompcie ani w wynikach narzędzi.
  - Agent odwołuje się wyłącznie do identyfikatora poświadczenia, np. `vault://site/moj-bank` lub `vault://smtp/praca`.
  - Narzędzie (np. kontroler Playwright lub klient SMTP) pobiera sekret w warstwie zaufanej tuż przed wypełnieniem pola `<input type="password">` lub autoryzacją połączenia.
  - **Filtr redakcji wyjścia (Secret Scrubber):** każde wyjście z terminala, przeglądarki i HTTP przechodzi przez szybki skaner (Aho-Corasick / regex) usuwający ewentualnie wyświetlone sekrety zanim trafią one do kontekstu LLM lub logów.

### 8.4. Integracja z usługami zewnętrznymi (Chmury, Poczta, Logowane Strony WWW)

1. **Dyski chmurowe (OneDrive, Google Drive, Dropbox, Nextcloud/WebDAV):**
   - Natywne konektory OAuth 2.0 (PKCE — bez konieczności ręcznego kopiowania sekretów dla standardowych integracji): **Microsoft Graph API** (OneDrive / SharePoint), **Google Drive API**, **WebDAV**.
   - Dodatkowo opcjonalny adapter **`rclone` (sidecar/external)**, który natychmiast otwiera dostęp do 70+ dostawców chmurowych (S3, Backblaze, pCloud, Box, Mega, SFTP) pod tym samym systemem uprawnień (`RO` / `RW-NoDelete` / `Full`).
2. **Poczta e-mail (Gmail, Outlook, dowolne IMAP/SMTP):**
   - **Gmail API (OAuth2)** oraz **Microsoft Graph Mail API (OAuth2)** — bezpieczne, ze szczegółowymi zakresami uprawnień (np. tylko odczyt + tworzenie szkiców).
   - **Uniwersalny klient IMAP + SMTP** (`imapflow` + `nodemailer` w sidecarze TS, wymuszony TLS/STARTTLS, hasła aplikacji w sejfie).
   - **Polityka bezpieczeństwa poczty:** domyślnie agent może _czytać_, _kategoryzować_ i _tworzyć szkice (Drafts)_; wysłanie wiadomości (`send_email`) wymaga zatwierdzenia użytkownika (HITL), chyba że użytkownik jawnie włączy auto-wysyłkę dla konkretnego agenta/odbiorcy.
3. **Dostęp do stron WWW wymagających logowania:**
   - Silnik **Playwright** z izolowanymi, szyfrowanymi profilami przeglądarek per usługa/agent.
   - Użytkownik w Ustawieniach dodaje wpis strony: `Nazwa`, `Domena/URL`, `Login`, `Hasło`, opcjonalnie `TOTP Seed` (do 2FA) lub `Zaloguj ręcznie raz w oknie przeglądarki i zapisz zaszyfrowaną sesję` (najlepsze rozwiązanie dla stron z MFA/Passkeys/CAPTCHA!).
   - Wbudowany **Domain Allowlist**: poświadczenia dla `example.com` mogą zostać wstrzyknięte **wyłącznie** na dokładnym originie `https://example.com` (ochrona przed phishingiem i prompt injection przekierowującym agenta na złośliwą domenę).

---

## 9. System Uczenia się, Pamięci, Skilli, Wtyczek i „Dreaming” (Fuzja OpenClaw + Hermes)

To serce przewagi konkurencyjnej MyAgent — zamiast statycznego chatbota, aplikacja buduje trwały, przejrzysty i kontrolowany przez użytkownika model wiedzy o nim, jego projektach i nawykach.

### 9.1. Architektura wielowarstwowej pamięci (Human-Readable Markdown + Indeks Wektorowy)

Wszystkie pliki pamięci przechowywane są w czytelnym formacie Markdown w katalogu profilu (`~/.myagent/memory/`), z pełną historią wersji (lokalne migawki/Git), edytowalne przez użytkownika bezpośrednio w UI:

| Plik / Magazyn                        | Przeznaczenie                                                                                                                                                                                        | Inspiracja                  | Budżet / Zasada ładowania                                                                                      |
| :------------------------------------ | :--------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | :-------------------------- | :------------------------------------------------------------------------------------------------------------- |
| **`USER.md`**                         | Profil użytkownika: styl komunikacji, preferowany język, strefa czasowa, stos technologiczny, nawyki, stałe reguły pracy, typowe problemy.                                                           | Hermes Agent                | Sztywny budżet (domyślnie ~1 500–2 500 znaków) — wstrzykiwany do promptu bazowego (chroni **prompt cache**!).  |
| **`MEMORY.md`**                       | Trwałe fakty długoterminowe: kluczowe decyzje, architektura aktywnych projektów, stałe zależności, sprawdzone rozwiązania.                                                                           | OpenClaw + Hermes           | Sztywny budżet (domyślnie ~2 500–4 000 znaków) + sekcje z tagami tematycznymi — wstrzykiwany na starcie sesji. |
| **`projects/<id>/PROJECT_MEMORY.md`** | Pamięć specyficzna dla konkretnego Projektu.                                                                                                                                                         | MyAgent Extension           | Ładowana wyłącznie w kontekście danego Projektu.                                                               |
| **`memory/YYYY-MM-DD.md`**            | Dzienniki dzienne — surowe, automatycznie zbierane obserwacje i streszczenia sesji z danego dnia.                                                                                                    | OpenClaw                    | Nie wstrzykiwane w całości; przeszukiwane przez Recall Store i konsolidowane w nocy.                           |
| **`memory/.dreams/recall.sqlite`**    | Krótkoterminowy **Recall Store** (SQLite + `sqlite-vec` + `FTS5`): kandydaci faktów, liczniki przywołań (`recallCount`), unikalne zapytania (`uniqueQueries`), sygnatury źródeł, znaczniki zaufania. | OpenClaw                    | Źródło wejściowe dla procesu Dreaming i dynamicznego wyszukiwania semantycznego.                               |
| **`DREAMS.md`**                       | Czytelny dziennik audytowy konsolidacji (Dream Diary) — opisuje co wydarzyło się w fazach Light, REM i Deep, co awansowało, co odrzucono i co zaproponowano usunąć.                                  | OpenClaw + `itpartypattaya` | Tylko dopisywany (append-only z rotacją miesięczną), podglądany w UI.                                          |
| **`memory/.dreams/staging/`**         | Artefakty propozycji zmian (diffy dla `MEMORY.md`, `USER.md`, `SKILL.md`) czekające na akceptację użytkownika.                                                                                       | `asimons81/hermes-dreaming` | Aktywne w trybie _Review_ lub _Hybrid_.                                                                        |

### 9.2. Hybrydowy Silnik „Dreaming” — synteza OpenClaw i 4 wtyczek `hermes-dreaming`

Poniżej zestawiono elementy, które łączymy w jeden konfigurowalny silnik **MyAgent Dreaming Engine**:

```mermaid
flowchart LR
    Logs["Rozmowy, Zadania Kanban,\nmemory/YYYY-MM-DD.md"] --> Light
    subgraph DreamCycle["Cykl Dreaming (Domyślnie Cron: 0 3 * * * lub ręcznie)"]
        Light["1. LIGHT SLEEP\n• Ekstrakcja sygnałów\n• Deduplikacja (Jaccard + Cosine)\n• Kwarantanna źródeł niezaufanych\n• Zapis do recall.sqlite\n(ZERO zapisu do MEMORY/USER.md)"]
        REM["2. REM SLEEP\n• Analiza okna 7-dniowego\n• Ekstrakcja tematów i wzorców (Minamaged18)\n• Wykrywanie powtarzalnych procedur\n  → Kandydaci na nowe SKILL.md\n• Wykrywanie przestarzałych faktów\n(ZERO zapisu do MEMORY/USER.md)"]
        Deep["3. DEEP SLEEP\n• Scoring 6-czynnikowy (OpenClaw)\n• Bramki: score>=0.8, recalls>=3, queries>=3\n• Klasyfikacja celu: USER.md vs MEMORY.md (alejandroiglesias)\n• Propozycja prune/update przez narzędzia (itpartypattaya)"]
        Light --> REM --> Deep
    end
    Deep --> Gate{"Tryb zatwierdzania"}
    Gate -->|"Auto (OpenClaw)"| Live["Zapis do MEMORY.md / USER.md\n(z zachowaniem budżetu znaków)"]
    Gate -->|"Staging Review (asimons81)"| Stage["Zapis diffów do staging/\n→ Powiadomienie w UI\n(Zatwierdź / Edytuj / Odrzuć)"]
    Stage -->|Po akceptacji| Live
    Deep --> Diary["Logowanie raportu do DREAMS.md"]
    REM --> SkillCand["Propozycje nowych Skilli (SKILL.md)"]
```

#### Szczegóły matematyczne i reguły bezpieczeństwa fazy Deep Sleep:

1. **Wzór scoringowy (zgodny z OpenClaw, z możliwością strojenia wag w Ustawieniach):**
   $$\text{Score} = 0.30 \cdot \text{Relevance} + 0.24 \cdot \text{Frequency} + 0.15 \cdot \text{QueryDiversity} + 0.15 \cdot \text{Recency} + 0.10 \cdot \text{Consolidation} + 0.06 \cdot \text{ConceptualRichness}$$
   - `Relevance (0.30)`: dopasowanie semantyczne do bieżących celów/projektów użytkownika i waga merytoryczna.
   - `Frequency (0.24)`: znormalizowana liczba wystąpień / przywołań faktu w rozmowach i zadaniach.
   - `QueryDiversity (0.15)`: różnorodność kontekstów/zapytań, w których fakt się pojawiał (zapobiega promocji szumu z jednej długiej rozmowy).
   - `Recency (0.15)`: wykładniczy zanik czasowy (świeższe sygnały mają wyższą wagę).
   - `Consolidation (0.10)`: potwierdzenie w wielu dniach/sesjach.
   - `ConceptualRichness (0.06)`: gęstość informacyjna (konkretne decyzje, reguły, ścieżki, nazwy zamiast ogólników).
2. **Twarde bramki promocji (Promotion Gates):**
   - `Score >= minScore` (domyślnie `0.80`)
   - `recallCount >= minRecallCount` (domyślnie `3`)
   - `uniqueQueries >= minUniqueQueries` (domyślnie `3`)
   - **Ochrona przed Memory Poisoning (Kwarantanna):** sygnały pochodzące z niezweryfikowanych stron WWW, obcych maili lub zewnętrznych dokumentów RAG są oznaczane jako `untrusted` i automatycznie blokowane przed promocją do `USER.md`/`MEMORY.md` (chyba że użytkownik ręcznie je zatwierdzi).
3. **Wybieralny tryb zapisu (łączenie wszystkich 4 podejść Hermes + OpenClaw):**
   - **Tryb `Staging / Review` _(Domyślny dla nowych użytkowników — wzorzec `asimons81`)_:** nocny cykl tworzy paczkę propozycji (dodania, aktualizacje, usunięcia przestarzałych wpisów, nowe skille). Rano użytkownik widzi w UI elegancki ekran „Poranny przegląd snów” (diff side-by-side) i jednym kliknięciem zatwierdza wybrane zmiany.
   - **Tryb `Auto` _(wzorzec OpenClaw + `alejandroiglesias`)_:** automatyczna promocja przez deterministyczne narzędzia pamięci (`memory_add`, `memory_update`, `memory_prune` — wzorzec `itpartypattaya`) z gwarancją limitu znaków i kopią zapasową przed zapisem.
   - **Tryb `Hybrid`:** fakty o bardzo wysokim scoringu (np. `>= 0.92`) promują się automatycznie, natomiast usunięcia, zmiany w `USER.md` oraz nowe skille trafiają do kolejki Staging Review.
4. **Dedykowany model do Dreamingu:** użytkownik może wskazać lekki/tani lub lokalny model (np. lokalny Qwen/Llama w nocy bez kosztów API), który wykona cykl o `03:00` (`0 3 * * *`) lub gdy komputer jest w stanie bezczynności.

### 9.3. System Skilli (`SKILL.md`) i Wtyczek (Plugins) — wzorzec Hermes

- **Standard `SKILL.md` (`agentskills.io`):**
  - Każdy skill to folder `skills/<slug>/` zawierający `SKILL.md` (YAML frontmatter: `name`, `description`, `triggers`, `required_tools`, `language` + instrukcja krok po kroku w Markdown) oraz opcjonalne `scripts/` i `references/`.
  - **Lazy Loading:** w prompcie systemowym ładowany jest wyłącznie lekki indeks (`name` + `description`); pełna treść `SKILL.md` wstrzykiwana jest dopiero wtedy, gdy zadanie pasuje do opisu skilla.
- **Automatyczne tworzenie skilli (Skill Synthesizer):**
  1. _Na żądanie z rozmowy / zadania Kanban:_ przycisk „Zapisz jako Skill” — agent analizuje przebieg rozmowy/zadania, odfiltrowuje jednorazowe dane (ścieżki, sekrety), wyciąga reużywalną procedurę i generuje szkic `SKILL.md` do edycji i zatwierdzenia.
  2. _Automatycznie w fazie REM Dreamingu:_ silnik wykrywa powtarzające się wzorce działań (np. użytkownik po raz trzeci prosi o specyficzny raport z maili + wrzucenie na OneDrive) i proponuje utworzenie nowego skilla w panelu Staging Review.
- **System Wtyczek (Plugins Architecture):**
  - Wtyczki dostarczają głębsze rozszerzenia: nowe konektory usług, serwery MCP, własne strategie Dreamingu (możliwość pisania własnych wtyczek jak `hermes-dreaming`), niestandardowe widoki UI czy w przyszłości moduł treningu modeli (Unsloth Fine-Tuning Plugin).
  - Manifest `plugin.json` z jawnymi uprawnieniami (capabilities) i instalacją z lokalnego katalogu lub repozytorium GitHub.

---

## 10. Kluczowe ryzyka techniczne i decyzje architektoniczne (ADR)

| ID         | Decyzja architektoniczna (ADR)                                                            | Uzasadnienie i mitygacja ryzyka                                                                                                                                               |
| :--------- | :---------------------------------------------------------------------------------------- | :---------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **ADR-01** | **Tauri 2 (Rust) + TypeScript Sidecar + C++ AI Sidecars**                                 | Minimalne zużycie RAM (kluczowe przy lokalnych LLM/Wideo), natywne bezpieczeństwo Windows, pełny ekosystem MCP/ACP/Playwright w TS, brak wymogu Pythona na starcie.           |
| **ADR-02** | **Jedna lokalna bramka LLM (OmniRoute-style) dla całej aplikacji i zewnętrznych CLI/IDE** | Unikamy duplikacji logiki providerów — Chaty, Agenci, Tłumacz, Dreaming, OpenCode i VS Code korzystają z jednego routera z fallbackiem, liczeniem kosztów i rotacją kont.     |
| **ADR-03** | **Trójwarstwowy FS Guard + Shadow Backup dla trybu `RW-NoDelete`**                        | Zamyka lukę obejścia uprawnień przez PowerShell i chroni dane użytkownika przed nieodwracalnym zniszczeniem lub nadpisaniem.                                                  |
| **ADR-04** | **Zero-Secret-in-Prompt + OS Keychain/DPAPI + SQLCipher**                                 | Nawet w przypadku ataku Prompt Injection (ze strony WWW lub maila) agent nie może wykradać haseł z kontekstu, bo nigdy ich nie widzi.                                         |
| **ADR-05** | **Centralny VRAM Orchestrator**                                                           | Zapobiega awariom OOM przy przełączaniu między lokalnym `llama-server` (LLM) a `sd-server` (Obrazy/Wideo) na konsumenckich kartach GPU (8–24 GB VRAM).                        |
| **ADR-06** | **Human-Readable Markdown Memory + Staged Dreaming**                                      | Pamięć w `USER.md` / `MEMORY.md` / `DREAMS.md` nie jest „czarną skrzynką” — użytkownik zawsze rozumie, czego agent się nauczył, i ma pełną kontrolę nad zatwierdzaniem zmian. |
| **ADR-07** | **i18n (PL/EN) i Rejestr Zakładek od Fazy 1**                                             | Wprowadzanie wielojęzyczności i modularnej nawigacji pod koniec projektu generuje ogromny dług techniczny; wbudowanie ich w fundament eliminuje refaktoryzację.               |

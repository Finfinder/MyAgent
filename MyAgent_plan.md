# MyAgent — Plan Implementacji (`MyAgent_plan.md`)

> **Cel dokumentu:** Kompletny, etapowy plan budowy aplikacji desktopowej **MyAgent** na podstawie rekomendacji z [MyAgent_reaserch.md](MyAgent_reaserch.md). Każda faza kończy się działającym, testowalnym przyrostem funkcjonalności i jest rozbita na konkretne kroki wykonawcze.
> **Architektura docelowa:** Tauri 2 (Rust Core) + React 19 / TypeScript (Frontend) + Node.js/TypeScript Orchestrator Sidecar + Natywne sidecary AI (`llama.cpp`, `stable-diffusion.cpp`, `whisper.cpp`) + Opcjonalny worker Python (`uv`).

---

## Przegląd Faz Implementacji

```mermaid
flowchart LR
    F0["Faza 0\nFundamenty"] --> F1["Faza 1\nUI, Menu D&D, PL/EN"]
    F1 --> F2["Faza 2\nSejf, FS Guard, Sandbox"]
    F2 --> F3["Faza 3\nModele (llama.cpp + OmniRoute)"]
    F3 --> F4["Faza 4\nChaty i Projekty"]
    F4 --> F5["Faza 5\nRAG (Baza Wiedzy)"]
    F4 --> F6["Faza 6\nObrazy, Wideo, Tłumacz"]
    F5 --> F7["Faza 7\nPamięć, Skille, Dreaming"]
    F7 --> F8["Faza 8\nAgenci i Kanban"]
    F8 --> F9["Faza 9\nCLI/IDE + Chmury/Mail/WWW"]
    F6 --> F10["Faza 10\nTesty, Audyt, Wydanie"]
    F9 --> F10
```

---

## Faza 0: Inicjalizacja Projektu, Monorepo i Fundamenty Infrastruktury

**Cel:** Przygotowanie czystej struktury projektu, komunikacji między warstwami (UI ↔ Rust ↔ TS Sidecar), bazy danych oraz standardów jakości kodu.

### Kroki do wykonania:

1. **Utworzenie struktury monorepo (`pnpm` + `Cargo workspace`):**
   - `apps/desktop` — aplikacja Tauri 2 (React 19, Vite, TypeScript, Tailwind CSS v4, shadcn/ui) + `src-tauri/` (Rust Core).
   - `packages/engine` — lokalny sidecar orkiestracji (Node.js/TypeScript) uruchamiany i nadzorowany przez Tauri.
   - `packages/shared` — współdzielone typy, kontrakty IPC/JSON-RPC, schematy Zod.
   - `plugins/` i `skills/` — katalogi dla wbudowanych wtyczek i domyślnych skilli (`SKILL.md`).
2. **Konfiguracja warstwy komunikacji (IPC & Local RPC):**
   - Zdefiniowanie bezpiecznego kanału między Rust Core a TS Sidecar (lokalny serwer HTTP/WebSocket na `127.0.0.1` z losowym tokenem uwierzytelniającym generowanym przy każdym starcie aplikacji).
   - Implementacja mechanizmu `Process Supervisor` w Rust (start, health-check, automatyczny restart przy awarii, czyste zamykanie procesów potomnych przy wyjściu z aplikacji).
3. **Inicjalizacja lokalnej bazy danych i struktury danych użytkownika (`~/.myagent/`):**
   - Konfiguracja SQLite (tryb WAL, migracje schematu) dla metadanych, ustawień, chatów, zadań Kanban i logów audytu.
   - Utworzenie standardowej hierarchii katalogów: `models/`, `memory/`, `memory/.dreams/`, `skills/`, `plugins/`, `projects/`, `trash-history/`, `logs/`.
4. **Konfiguracja narzędzi jakości i testów:**
   - ESLint (w tym reguła wymuszająca tłumaczenia `i18next/no-literal-string`), Prettier, `clippy` + `rustfmt`, Vitest (frontend/engine), `cargo test` (Rust).

**Kryterium ukończenia:** Pusta aplikacja Tauri 2 uruchamia się na Windows, automatycznie startuje i zatrzymuje TS Sidecar, nawiązuje uwierzytelnioną komunikację oraz inicjalizuje bazę SQLite i katalog `~/.myagent/`.

---

## Faza 1: Szkielet UI (Unsloth-style), Przeciągane Menu (Drag-and-Drop), Dwujęzyczność (PL/EN) i Ustawienia Bazowe

**Cel:** Zbudowanie pełnego szkieletu interfejsu użytkownika wzorowanego na Unsloth Desktop z działającym sortowaniem menu, pełną obsługą języka polskiego i angielskiego oraz telemetrią sprzętową.

### Kroki do wykonania:

1. **Implementacja systemu i18n (`PL` i `EN`):**
   - Konfiguracja `i18next` + `react-i18next` z pełnym typowaniem TypeScript oraz plikami słowników `locales/pl/*.json` i `locales/en/*.json`.
   - Dodanie przełącznika języka w Ustawieniach (natychmiastowa zmiana UI) oraz osobnego ustawienia domyślnego języka odpowiedzi AI i pamięci.
2. **Budowa Rejestru Zakładek (`NavRegistry`) i Menu Bocznego z Drag-and-Drop:**
   - Zarejestrowanie wszystkich 10 wymaganych widoków: **Modele**, **Chaty**, **Projekty**, **Obrazy**, **Wideo**, **Tłumacz**, **RAG**, **Agenci**, **Kanban**, **Ustawienia**.
   - Implementacja przeciągania i upuszczania kolejności pozycji w menu przy użyciu `@dnd-kit/core` + `@dnd-kit/sortable` z płynną animacją, obsługą klawiatury i natychmiastowym zapisem kolejności w SQLite.
   - Dodanie opcji zwijania menu (tryb kompaktowy), ukrywania wybranych zakładek, przywracania domyślnej kolejności oraz przygotowanie punktu rozszerzenia dla przyszłych wtyczek (np. przyszły moduł _Trening_).
3. **Komponenty wspólne i układ główny:**
   - System motywów (ciemny domyślny wzorowany na Unsloth + jasny), globalna paleta poleceń (`Ctrl+K`), centrum powiadomień (toasty + historia zdarzeń w tle).
   - Moduł telemetrii sprzętowej w Rust (`sysinfo` + NVML/DXGI/Vulkan) wyświetlający w stopce menu aktualne użycie CPU, RAM, GPU i VRAM.
4. **Bazowa zakładka „Ustawienia”:**
   - Sekcje: Ogólne (język, motyw, katalog danych, układ menu), Sprzęt i GPU (wybór backendu CUDA/Vulkan/ROCm/CPU, limit VRAM), Diagnostyka i Logi.

**Kryterium ukończenia:** Wszystkie 10 zakładek są nawigowalne, ich kolejność można dowolnie zmieniać przez Drag-and-Drop (stan przetrwa restart), cała aplikacja przełącza się w locie między PL i EN, a stopka pokazuje realne zużycie RAM/VRAM.

---

## Faza 2: Bezpieczeństwo — Sejf Poświadczeń (Credential Vault), FS Policy Guard i Piaskownica (Sandbox)

**Cel:** Zbudowanie twardych fundamentów bezpieczeństwa w Rust _zanim_ modele i agenci uzyskają dostęp do plików, powłoki lub internetu.

### Kroki do wykonania:

1. **Implementacja Szyfrowanego Sejfu Poświadczeń (Credential Vault):**
   - Przechowywanie klucza głównego (MEK) w natywnym sejfie OS (**Windows Credential Manager / DPAPI**, macOS Keychain, Linux Secret Service).
   - Opcjonalne zabezpieczenie hasłem głównym (**Argon2id**) lub biometrią **Windows Hello**.
   - Szyfrowany magazyn sekretów (**SQLCipher** / **AES-256-GCM**) obsługujący typy wpisów: `API Key`, `OAuth Token`, `SMTP/IMAP`, `Cloud Storage`, `Website Login` (URL + login + hasło + opcjonalny TOTP).
   - Mechanizm referencji `vault://<id>` oraz **Secret Scrubber** (automatyczne maskowanie wartości sekretów w logach, strumieniach terminala i kontekście LLM — zasada _Zero-Secret-in-Prompt_).
2. **Implementacja FS Policy Guard (3 poziomy uprawnień dla dysków i folderów):**
   - Konfiguracja reguł ścieżek z 3 poziomami dostępu:
     - `RO` (_Tylko do odczytu_),
     - `RW-NoDelete` (_Odczyt i zapis bez możliwości usuwania_),
     - `Full` (_Pełny dostęp_).
   - Kanonikalizacja ścieżek i blokada obejścia przez dowiązania symboliczne (`symlink escape`) i `../`.
   - Automatyczny **Shadow Backup** przed każdą edycją pliku w trybie `RW-NoDelete` (zapisywany w `.myagent/trash-history/` z możliwością przywrócenia jednym kliknięciem w UI) oraz blokada usuwania i wyzerowania pliku.
3. **Ochrona powłoki systemowej (PowerShell / Terminal Command Guard):**
   - Klasyfikator ryzyka komend (parser AST dla PowerShell/Bash): rozróżnienie operacji odczytu, zapisu, modyfikacji sieci i operacji destrukcyjnych (`Remove-Item`, `rm`, `del`, `Format-*`, itp.).
   - Wymuszanie trybu `RW-NoDelete` na poziomie powłoki (blokada komend usuwających + opcjonalne wsparcie Windows NTFS ACL `DENY Delete` na chronionych folderach) oraz kolejka zatwierdzania **Human-in-the-Loop (HITL)** dla komend wysokiego ryzyka.
4. **Implementacja Piaskownicy (Sandbox Manager):**
   - **Tryb A (Kontenerowy):** automatyczne wykrywanie Docker/Podman lub WSL2, uruchamianie izolowanych kontenerów z precyzyjnym montowaniem wolumenów (`:ro` / `:rw`), limitami CPU/RAM i przełącznikiem dostępu do sieci.
   - **Tryb B (Natywny Zero-Config na Windows):** izolowany katalog roboczy + **Windows Job Objects** (limity pamięci/CPU/drzewa procesów) + **AppContainer** / ograniczony token, działający bez konieczności instalacji Dockera.
5. **Dziennik Audytu i Panel Bezpieczeństwa w Ustawieniach:**
   - Zapis każdej operacji plikowej, komendy shell i użycia sejfu w tabeli audytu SQLite.
   - UI w Ustawieniach do zarządzania profilami uprawnień, listą dozwolonych dysków/folderów oraz wpisami w Sejfie.

**Kryterium ukończenia:** Testy automatyczne potwierdzają, że: (1) w trybie `RO` zapis i usuwanie są niemożliwe, (2) w trybie `RW-NoDelete` zapis tworzy kopię zapasową, a usuwanie jest blokowane zarówno przez FS API, jak i PowerShell Guard, (3) sekrety nie występują otwartym tekstem na dysku ani w wyjściu Secret Scrubbera, (4) zadania w trybie Piaskownicy nie mają dostępu do plików hosta.

---

## Faza 3: Moduł „Modele” — Lokalny `llama.cpp` (Hugging Face) + Bramka w stylu OmniRoute

**Cel:** Pełne zarządzanie lokalnymi modelami GGUF (jak w Unsloth Desktop) połączone z uniwersalnym routerem chmurowym i bramką dla CLI/IDE (jak w OmniRoute).

### Kroki do wykonania:

1. **Menedżer binarek i runtime `llama.cpp` (`llama-server`):**
   - Automatyczne pobieranie i aktualizacja prekompilowanych binarek `llama-server` dopasowanych do wykrytego GPU (`CUDA`, `Vulkan`, `ROCm`, `Metal`, `CPU`).
   - Nadzór cyklu życia instancji (wiele równoległych slotów: np. główny model czatowy + lekki model embeddingowy), odczyt metryk `tok/s`, użycia KV-cache i logów na żywo.
2. **Integracja z Hugging Face Hub i Menedżer Pobierania:**
   - Przeglądarka modeli GGUF z filtrowaniem (parametry, kwantyzacja, obsługa `vision`/`tools`/`thinking`, tagi `unsloth`), obsługa `HF_TOKEN` z Sejfu.
   - Kalkulator kompatybilności VRAM/RAM przed pobraniem.
   - Wielowątkowe pobieranie z wznawianiem (`HTTP Range`), obsługą plików dzielonych (`split GGUF`) i walidacją SHA-256.
3. **Konfiguracja parametrów modelu lokalnego:**
   - Panel ustawień per model: długość kontekstu (`ctx-size`), liczba warstw na GPU (`n-gpu-layers`), `flash-attn`, kwantyzacja KV-cache, prompt caching, edytor szablonu chatu (`chat-template`) i presety parametrów próbkowania.
4. **Dostawcy chmurowi, wielokontowość i Bramka OmniRoute (`http://127.0.0.1:<port>/v1`):**
   - Adaptery dostawców: OpenAI, Anthropic, Google Gemini, DeepSeek, Mistral, Groq, OpenRouter, xAI, Ollama/LM Studio (zdalne) oraz własne endpointy OpenAI/Anthropic-compatible.
   - Obsługa wielu kluczy/kont dla jednego dostawcy (rotacja round-robin, śledzenie limitów i kosztów).
   - **Smart Routing & Fallback:** tworzenie aliasów modeli (np. `smart-default`, `coding-tier`, `local-only`) z łańcuchem przełączania awaryjnego (_Lokalny → Subskrypcja → API → Tani → Darmowy_) na błędy `429` / `5xx` / przekroczenie budżetu.
   - Opcjonalna optymalizacja/kompresja długiego kontekstu i statystyki zużycia tokenów/kosztów w UI.
5. **Konektor „Wyeksponuj do CLI i IDE”:**
   - Zarządzanie lokalnymi kluczami dostępowymi dla zewnętrznych aplikacji oraz generator gotowych konfiguracji jednym kliknięciem dla **OpenCode**, **Hermes**, **VS Code (Continue/Cline/Copilot)**, **Claude Code**, **Gemini CLI**, **Codex CLI**, **Cursor**.

**Kryterium ukończenia:** Użytkownik może wyszukać i pobrać model GGUF z Hugging Face, uruchomić go na `llama-server`, dodać dostawcę chmurowego, skonfigurować profil fallbackowy i wysłać do niego zapytanie zarówno z aplikacji, jak i z zewnętrznego klienta (np. `curl` lub CLI) przez lokalny endpoint `/v1/chat/completions`.

---

## Faza 4: Moduły „Chaty” i „Projekty”

**Cel:** Stworzenie dopracowanego, codziennego środowiska konwersacyjnego i projektowego wzorowanego na Unsloth Desktop, zintegrowanego z routerem modeli oraz systemem uprawnień.

### Kroki do wykonania:

1. **Interfejs zakładki „Chaty”:**
   - Lista konwersacji (foldery, przypinanie, wyszukiwanie pełnotekstowe FTS5, eksport do Markdown/JSON).
   - Strumieniowanie odpowiedzi SSE z renderowaniem Markdown, podświetlaniem składni, LaTeX (KaTeX), diagramami Mermaid, zwijanymi blokami rozumowania (`<think>` / reasoning) oraz wizualizacją wywołań narzędzi (Tool Call cards).
   - Gałęzie rozmowy (edycja wcześniejszej wiadomości tworzy nową gałąź bez utraty poprzedniej), regeneracja oraz tryb porównawczy (Split View dla dwóch modeli).
   - Obsługa załączników: obrazy (dla modeli VLM), pliki tekstowe/kod, PDF.
2. **Integracja narzędzi i przełącznika Piaskownica vs System w Chacie:**
   - Przełącznik w pasku czatu: _Tryb Bezpieczny (tylko rozmowa)_ / _Piaskownica (kod + scratchpad)_ / _Dostęp do Systemu (wg wybranego profilu FS Guard + HITL)_.
   - Wbudowane wyszukiwanie w sieci (Web Search + pobieranie treści stron) i uruchamianie kodu w piaskownicy z podglądem wyniku (jak w Unsloth Desktop).
3. **Zakładka „Projekty”:**
   - Tworzenie przestrzeni roboczych z własnym tytułem, opisem, instrukcją systemową (`PROJECT.md`), domyślnym profilem modelu i przypiętymi lokalnymi folderami (z indywidualnym ustawieniem `RO` / `RW-NoDelete` / `Full`).
   - Filtrowanie chatów, plików i zadań w obrębie wybranego projektu oraz widok podsumowania projektu.

**Kryterium ukończenia:** Użytkownik prowadzi rozmowy z modelami lokalnymi i chmurowymi, korzysta z narzędzi w piaskownicy lub kontrolowanym dostępie do dysku z oknem zatwierdzania akcji, oraz organizuje pracę w Projektach.

---

## Faza 5: Moduł „RAG” — Zarządzanie Lokalną Bazą Wiedzy

**Cel:** Zbudowanie wydajnego, lokalnego silnika wyszukiwania hybrydowego z czytelnym panelem zarządzania bazami wiedzy, dostępnego dla Chatów, Projektów i Agentów.

### Kroki do wykonania:

1. **Silnik indeksowania i baza wektorowa (LanceDB Embedded):**
   - Konfiguracja osadzonej bazy **LanceDB** (wektory + natywny indeks pełnotekstowy Tantivy BM25).
   - Integracja lokalnego serwera embeddingów (`llama-server --embedding`, domyślnie rekomendowany wielojęzyczny `BGE-M3` dla PL/EN) z opcją wyboru embeddingów chmurowych oraz opcjonalnego Cross-Encoder Rerankera (`bge-reranker-v2-m3`).
2. **Pipeline parsowania i podziału dokumentów (Ingestion Pipeline):**
   - Natywne parsery bez Pythona: PDF, DOCX, XLSX, PPTX, Markdown, TXT, HTML/URL, repozytoria kodu (chunking świadomy składni przez `tree-sitter`).
   - Opcjonalny adapter **IBM Docling** (instalowany jednym kliknięciem w izolowanym środowisku `uv`) dla trudnych PDF-ów z tabelami i OCR.
   - Obsługa obserwatora plików (**File Watcher**) automatycznie reindeksującego zmienione pliki w podpiętych folderach.
3. **Interfejs zakładki „RAG”:**
   - Zarządzanie kolekcjami wiedzy (tworzenie, dodawanie plików/folderów/URL, pasek postępu indeksowania, statystyki liczby chunków i rozmiaru).
   - **Inspektor fragmentów (Chunk Viewer)** i **Piaskownica zapytań (Retrieval Debugger)** pokazująca osobno wynik Vector, wynik BM25 i końcowy ranking po RRF/Reranku.
4. **Podpięcie RAG do Chatów i Projektów:**
   - Wybór jednej lub wielu kolekcji RAG w oknie chatu lub ustawieniach projektu.
   - Wstrzykiwanie kontekstu z klikalnymi cytowaniami otwierającymi podgląd źródłowego fragmentu dokumentu.

**Kryterium ukończenia:** Użytkownik tworzy kolekcję RAG z polskich i angielskich dokumentów PDF/Markdown/kodu, sprawdza jakość wyszukiwania hybrydowego w debuggerze i uzyskuje w Chacie odpowiedzi z dokładnymi cytowaniami źródeł.

---

## Faza 6: Moduły Multimedialne i Językowe — „Obrazy”, „Wideo” i „Tłumacz”

**Cel:** Uzupełnienie środowiska o lokalne i chmurowe narzędzia generowania multimediów oraz wielomodalny tłumacz (jak w Unsloth Desktop), z inteligentnym zarządzaniem pamięcią VRAM.

### Kroki do wykonania:

1. **Centralny VRAM Orchestrator (Rust):**
   - Kolejka zadań GPU koordynująca `llama-server` i `sd-server`: automatyczne zwalnianie VRAM z nieaktywnych modeli LLM przed uruchomieniem generacji obrazu/wideo i opcjonalne ponowne ładowanie po zakończeniu.
2. **Zakładka „Obrazy” (_Images_):**
   - Integracja natywnego sidecara **`stable-diffusion.cpp` (`sd-server`)** obsługującego modele GGUF (FLUX, Qwen-Image, SDXL) pobierane z Hugging Face (wspólny menedżer pobierania z Fazy 3).
   - Opcjonalny konektor **ComfyUI API** (import/uruchamianie własnych grafów JSON) oraz adaptery chmurowe (OpenAI Image, Imagen, Fal/Replicate).
   - Funkcje UI: Text-to-Image, Image-to-Image, Inpainting (prosty edytor maski), Upscaling, wsparcie LoRA, historia generacji i galeria z metadanymi promptu/seeda.
3. **Zakładka „Wideo” (_Video_):**
   - Obsługa lokalnych modeli wideo GGUF (Wan 2.1/2.2, LTX-Video) przez `sd-server` / ComfyUI oraz dostawców chmurowych (Veo, Runway, Fal).
   - Tryby Text-to-Video i Image-to-Video, kolejka renderowania w tle z podglądem postępu klatek, wbudowany odtwarzacz i biblioteka klipów.
4. **Zakładka „Tłumacz” (_Translator_):**
   - _Tekst:_ dwupanelowy tłumacz z auto-wykrywaniem języka, wyborem stylu/rejestru, słownikiem terminów (glosariuszem) i wyborem modelu (lokalny/chmurowy).
   - _Dokumenty:_ tłumaczenie plików PDF/DOCX/MD/JSON/SRT/VTT z zachowaniem struktury i eksportem wyniku.
   - _Audio i Napisy:_ integracja sidecara **`whisper.cpp`** (transkrypcja → tłumaczenie → eksport SRT/VTT).
   - _Obrazy:_ wykrywanie tekstu (VLM z `llama.cpp` lub OCR) + tłumaczenie + opcjonalne nałożenie przetłumaczonego tekstu na obraz (overlay).

**Kryterium ukończenia:** Użytkownik generuje obrazy i krótkie wideo bez błędu przepełnienia VRAM (automatyczne przełączanie z LLM) oraz tłumaczy tekst, plik dokumentu, napisy audio i obraz.

---

## Faza 7: System Uczenia się, Pamięci, Skilli (`SKILL.md`), Wtyczek i Silnik „Dreaming” (OpenClaw + Hermes)

**Cel:** Nadanie aplikacji zdolności trwałego uczenia się o użytkowniku, konsolidacji wspomnień w nocy oraz automatycznego tworzenia reużywalnych umiejętności.

### Kroki do wykonania:

1. **Warstwa Pamięci Trwałej i Krótkoterminowej:**
   - Utworzenie i zarządzanie plikami `USER.md`, `MEMORY.md`, `DREAMS.md`, `memory/YYYY-MM-DD.md` oraz bazą krótkoterminową `memory/.dreams/recall.sqlite` (`sqlite-vec` + `FTS5`).
   - Egzekwowanie konfigurowalnych budżetów znaków dla `USER.md` (~2 000 znaków) i `MEMORY.md` (~3 500 znaków) z zachowaniem stabilności prompt cache.
   - Automatyczne zbieranie sygnałów (obserwator sesji chatów i zadań Kanban) zapisujące wpisy z metadanymi: `source_trust` (`user_direct`, `agent_verified`, `untrusted_external`), `recall_count`, `unique_queries`, `timestamps`, `concept_tags`.
2. **Implementacja Hybrydowego Silnika „Dreaming” (`Light → REM → Deep`):**
   - **Faza 1 — Light Sleep:** skanowanie logów dziennych i sesji, deduplikacja (Jaccard + Cosine), kwarantanna źródeł `untrusted`, aktualizacja `recall.sqlite` (twardy zakaz zapisu do `MEMORY.md`/`USER.md`).
   - **Faza 2 — REM Sleep (wzorzec OpenClaw + `Minamaged18`):** analiza okna 7-dniowego, ekstrakcja powtarzających się tematów, wykrywanie sprzeczności i przestarzałych faktów, oraz wykrywanie powtarzalnych procedur jako **kandydatów na nowe Skille**.
   - **Faza 3 — Deep Sleep (wzorzec OpenClaw + `alejandroiglesias` + `itpartypattaya`):**
     - Implementacja 6-czynnikowego scoringu: `0.30*relevance + 0.24*frequency + 0.15*query_diversity + 0.15*recency + 0.10*consolidation + 0.06*conceptual_richness` (wagi edytowalne w Ustawieniach).
     - Bramki promocji: `minScore >= 0.80`, `minRecallCount >= 3`, `minUniqueQueries >= 3` + blokada wpisów w kwarantannie.
     - Rozdzielenie celu promocji: preferencje/nawyki → `USER.md`, fakty/projekty/decyzje → `MEMORY.md`.
     - Wykonywanie zmian wyłącznie przez deterministyczne narzędzia pamięci (`memory_add`, `memory_update`, `memory_prune`) z migawką backupu.
   - **Harmonogram i Logowanie:** wbudowany scheduler cron (domyślnie `0 3 * * *` z detekcją uśpienia/uruchomieniem przy starcie, jeśli ominięto termin), wybór dedykowanego modelu do Dreamingu (np. lokalnego), pełny zapis przebiegu w `DREAMS.md`.
3. **Tryby Zatwierdzania i UI „Poranny Przegląd Snów” (wzorzec `asimons81`):**
   - Konfigurowalny tryb pracy: `Staging Review` (domyślny) / `Auto` / `Hybrid` (auto powyżej wysokiego progu, reszta do przeglądu).
   - Zapis proponowanych zmian w `memory/.dreams/staging/` jako czytelnych artefaktów diff.
   - Ekran w UI (dostępny z zakładki Agenci/Pamięć i powiadomień): podgląd edytorów `USER.md`, `MEMORY.md`, dziennika `DREAMS.md`, statystyk scoringu oraz panel akceptacji/edycji/odrzucenia proponowanych wspomnień i usunięć.
4. **System Skilli (`SKILL.md`) i Automatyczny Skill Synthesizer (wzorzec Hermes):**
   - Obsługa standardu `agentskills.io` (`skills/<name>/SKILL.md` + `scripts/` + `references/`) z **Lazy Loadingiem** (do promptu trafiają tylko metadane `name` + `description`).
   - **Skill Synthesizer:** przycisk „Utwórz Skill z tej rozmowy / zadania” + automatyczne propozycje skilli generowane w fazie REM Dreamingu (z filtrem usuwającym sekrety i dane jednorazowe, otwierane w edytorze przed zapisem).
5. **System Wtyczek (Plugins SDK):**
   - Specyfikacja manifestu `plugin.json` (uprawnienia, hooki cyklu życia, własne narzędzia, własne strategie Dreamingu, dodatkowe panele UI).
   - Menedżer wtyczek w Ustawieniach (instalacja z katalogu lokalnego lub GitHub, włączanie/wyłączanie, podgląd uprawnień).

**Kryterium ukończenia:** Po serii rozmów i uruchomieniu cyklu Dreaming (ręcznie lub z harmonogramu) system poprawnie wylicza 6-czynnikowy scoring, loguje raport do `DREAMS.md`, blokuje dane z niezaufanego źródła, tworzy paczkę propozycji dla `USER.md`, `MEMORY.md` i nowego `SKILL.md`, a po zatwierdzeniu w UI kolejne chaty natychmiast korzystają z nowej wiedzy i skilla.

---

## Faza 8: Moduł „Agenci” i „Kanban” — Orkiestracja Wieloagentowa

**Cel:** Umożliwienie tworzenia wyspecjalizowanych agentów oraz zlecania im pracy asynchronicznej i zespołowej za pomocą tablicy Kanban.

### Kroki do wykonania:

1. **Zakładka „Agenci” (Kreator i Biblioteka Agentów):**
   - Kreator konfiguracji agenta: nazwa, rola, prompt systemowy, model / profil routingu, budżet tokenów i limit kroków, przypisane kolekcje RAG, włączone Skille i Wtyczki, profil bezpieczeństwa (**Piaskownica** vs **System** + konkretne foldery `RO`/`RW-NoDelete`/`Full`), zasady HITL, zakres pamięci.
   - Zestaw 5–6 gotowych szablonów startowych (np. _Asystent Ogólny_, _Architekt/Programista_, _Analityk Dokumentów RAG_, _Asystent Poczty i Chmury_, _Badacz Web_).
2. **Silnik wykonawczy Agent Runtime:**
   - Pętla agentowa (Plan → Act → Observe → Reflect) z obsługą równoległych wywołań narzędzi, wstrzymywania na krokach wymagających zatwierdzenia (HITL), zapisem checkpointów w SQLite (możliwość wznowienia po restarcie aplikacji) i raportowaniem zużycia tokenów/kosztów.
   - Wsparcie delegacji (agent-koordynator może tworzyć podzadania dla innych agentów).
3. **Zakładka „Kanban” (Tablica Zadań dla Agentów):**
   - Konfigurowalne kolumny (`Backlog`, `Do zrobienia`, `W trakcie`, `Wymaga akceptacji`, `Przegląd`, `Zakończone`) z Drag-and-Drop (`@dnd-kit`).
   - Karty zadań: tytuł, opis, kryteria akceptacji, powiązany Projekt, przypisany Agent (lub sekwencja/zespół agentów), priorytet, zależności między kartami, terminy i wyzwalacze cykliczne (cron / zdarzenie pliku).
   - **Panel szczegółów zadania na żywo:** strumień kroków i logów agenta, lista zmienionych plików z widokiem diff, podgląd artefaktów, przyciski _Start / Pauza / Wznów / Zatwierdź / Odrzuć z uwagami_ oraz przycisk _„Zapisz przebieg jako Skill”_.

**Kryterium ukończenia:** Użytkownik tworzy dwóch agentów z różnymi uprawnieniami, dodaje karty na tablicy Kanban, przesuwa zadanie do `Do zrobienia`, obserwuje wykonanie w czasie rzeczywistym, zatwierdza akcję wymagającą HITL i odbiera gotowy wynik z możliwością zapisu procedury jako Skill.

---

## Faza 9: Integracje Zewnętrzne — CLI/IDE (OpenCode, Hermes, VS Code) oraz Usługi (Chmury, Poczta, Logowane Strony WWW)

**Cel:** Połączenie MyAgent ze środowiskiem programistycznym użytkownika oraz jego codziennymi usługami chmurowymi, pocztowymi i webowymi.

### Kroki do wykonania:

1. **Wykrywanie i Konfiguracja Środowisk CLI i IDE (w Ustawieniach):**
   - Automatyczny skaner wykrywający zainstalowane narzędzia (`opencode`, `hermes`, `code` / VS Code, `claude`, `gemini`, `codex`, `git`, `docker`, `rclone`) wraz z weryfikacją wersji i ścieżek.
   - Przełączniki udostępniania wybranych środowisk konkretnym agentom.
2. **Adaptery CLI / IDE (dwukierunkowa współpraca):**
   - **OpenCode Adapter:** integracja przez protokół **ACP** (`opencode acp`, JSON-RPC 2.0) oraz REST/SSE (`opencode serve`) — przekazywanie zadań koderskich z Kanbanu i Chatów bezpośrednio do OpenCode z przekierowaniem pytań o uprawnienia do UI MyAgent.
   - **Hermes Adapter:** delegacja zadań do CLI Hermes + synchronizacja katalogów `skills/` (`SKILL.md`) i opcjonalnie `USER.md`/`MEMORY.md`.
   - **VS Code Bridge:** otwieranie projektów/diffów przez `code` CLI + opcjonalne lekkie rozszerzenie VS Code łączące się po lokalnym WebSocket/MCP (odczyt aktywnych kart, diagnostyki błędów LSP i uruchamianie zadań terminala).
   - **Serwer MCP MyAgent:** wystawienie baz RAG, pamięci (`MEMORY.md`/`USER.md`), narzędzi Sejfu i zadań Kanban jako lokalnego serwera MCP, z którego mogą korzystać OpenCode, Hermes, VS Code i inne narzędzia.
3. **Konektory Dysków Chmurowych (OneDrive, Google Drive, WebDAV, `rclone`):**
   - Przepływ logowania OAuth 2.0 (PKCE) z zapisem tokenów wyłącznie w Sejfie.
   - Narzędzia chmurowe objęte tym samym systemem 3 poziomów uprawnień (`RO` / `RW-NoDelete` / `Full`): listowanie, wyszukiwanie, pobieranie, wgrywanie, indeksowanie wybranego folderu z chmury bezpośrednio do RAG.
4. **Konektor Poczty E-mail (Gmail, Outlook, dowolny IMAP/SMTP):**
   - Konfiguracja kont w Ustawieniach (OAuth2 dla Google/Microsoft + formularz IMAP/SMTP z testem połączenia TLS/STARTTLS).
   - Narzędzia dla Chatów i Agentów: wyszukiwanie, czytanie wątków, pobieranie załączników (z oznaczaniem treści jako `untrusted_external` dla ochrony przed Prompt Injection!), tworzenie szkiców, wysyłanie wiadomości (domyślnie chronione bramką zatwierdzania HITL).
5. **Konektor Stron WWW wymagających logowania (Playwright + Credential Injection):**
   - Panel w Ustawieniach: dodawanie stron (URL/domena, poświadczenia w Sejfie, opcjonalny generator TOTP 2FA, przycisk _„Otwórz okno i zaloguj ręcznie, aby zapisać szyfrowaną sesję”_).
   - Bezpieczny sterownik Playwright: izolowane szyfrowane profile, ścisły **Domain Allowlist** (poświadczenia nigdy nie są wstrzykiwane na obcą domenę), wstrzykiwanie haseł wyłącznie w warstwie zaufanej bez przekazywania ich do LLM, obsługa zrzutów ekranu z maskowaniem pól wrażliwych.

**Kryterium ukończenia:** Agent z Kanbanu potrafi delegować zadanie koderskie do OpenCode/VS Code, pobrać załącznik z maila (IMAP/Gmail), zaktualizować plik na OneDrive w trybie `RW-NoDelete` lub odczytać dane z zalogowanej strony WWW — bez ujawnienia ani jednego hasła w kontekście modelu.

---

## Faza 10: Stabilizacja, Audyt Bezpieczeństwa, Wydajność i Wydanie (v1.0)

**Cel:** Utwardzenie bezpieczeństwa, optymalizacja zasobów, weryfikacja kompletności tłumaczeń i przygotowanie instalatora produkcyjnego.

### Kroki do wykonania:

1. **Audyt bezpieczeństwa i testy penetracyjne (Red-Teaming):**
   - Scenariusze ataku Prompt Injection (ze strony WWW i z treści maila) próbujące wykraść hasła z Sejfu, usunąć pliki w trybie `RW-NoDelete` lub zatruć pamięć `USER.md`/`MEMORY.md` (weryfikacja kwarantanny Dreamingu).
   - Weryfikacja wycieku pamięci i zamykania procesów osieroconych (`llama-server`, `sd-server`, Playwright, PTY).
2. **Testy E2E i optymalizacja wydajności:**
   - Testy automatyczne głównych ścieżek (Playwright/WebDriver dla Tauri): Drag-and-Drop menu, zmiana języka PL/EN, pobranie i uruchomienie modelu, cykl RAG, cykl Dreaming, przepływ Kanban.
   - Profilowanie zużycia RAM (cel: powłoka < 100 MB w idle) i poprawności zwalniania VRAM przy przełączaniu LLM ↔ Obrazy/Wideo.
3. **Kompletność dwujęzyczności i dokumentacja:**
   - Automatyczna weryfikacja 100% zgodności kluczy między `locales/pl` i `locales/en` (brak brakujących tłumaczeń i surowych tekstów).
   - Instrukcja użytkownika (PL/EN) oraz dokumentacja SDK dla twórców wtyczek (`plugin.json`) i skilli (`SKILL.md`).
4. **Pakowanie i dystrybucja:**
   - Konfiguracja bundlera Tauri 2 dla Windows (instalator `.msi` / `.exe` NSIS z podpisem kodu, opcjonalnie macOS `.dmg` i Linux `.AppImage`/`.deb`).
   - Konfiguracja mechanizmu bezpiecznych aktualizacji (`tauri-plugin-updater`) oraz automatycznych kopii zapasowych profilu `~/.myagent/`.

**Kryterium ukończenia:** Aplikacja przechodzi wszystkie testy E2E i scenariusze bezpieczeństwa, buduje się w czysty instalator Windows, posiada 100% pokrycia PL/EN i jest gotowa do codziennej pracy produkcyjnej (v1.0) z otwartą architekturą pluginową na przyszły moduł treningu modeli.

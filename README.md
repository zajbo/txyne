# Txyne – POC

Lehký univerzální překladač pro Windows, který běží na lokálním LLM. Je to jeden soubor `txyne.exe` (cca 8 MB) v Rustu s GUI v egui, bez runtime, bez WebView a bez instalátoru.

## Spuštění
1. Spusť `txyne.exe`. Windows SmartScreen může varovat (exe není podepsané): *Další informace → Přesto spustit*.
2. **Settings → Own engine → Install engine**: stáhne oficiální llama.cpp (CPU nebo Vulkan) z GitHubu.
3. **Models → Test this computer**: změří CPU, RAM a propustnost paměti a navrhne model. Klikni na **Download**.
4. **Translate**: piš nebo vkládej text, **Ctrl+Enter** přeloží.
5. Globální zkratka **Ctrl+Alt+T** (dá se změnit): vezme označený text v libovolné aplikaci, otevře Txyne a rovnou přeloží. Dalším stiskem nebo Esc okno schováš do tray.

Alternativa ke kroku 2: **Settings → API endpoint**, např. Ollama `http://localhost:11434/v1` nebo LM Studio `http://localhost:1234/v1`.

## Funkce
| | |
|---|---|
| Detekce jazyka | Zaškrtávátko **Auto-detect**: před překladem se model krátkým dotazem zeptá na jazyk (ISO kód). Odškrtnutí zobrazí seznam jazyků. Lokální odhad (whatlang + pravidla CZ/SK) slouží jako náhled a záloha. |
| Chytrý pár | Text v CZ/SK se překládá do EN, cokoliv jiného do CZ. Obojí jde nastavit, cílový jazyk se dá vybrat i ručně. |
| Vlastní engine | `llama-server` se stahuje na vyžádání a běží skrytě na 127.0.0.1. Model zůstává v RAM po nastavenou dobu (0 = do ukončení aplikace) a při ukončení Txyne se uvolní (Job Object ukončí engine i při pádu aplikace). |
| Modely | Katalog GGUF z Hugging Face (Qwen3, Gemma 3), odhad tk/s podle tvého HW, vlastní HF repo, seznam stažených modelů, mazání. |
| Generování | Teplota a systémový prompt s proměnnými `{source}` `{target}`. |
| Stavový řádek | Engine nebo endpoint a model, tk/s posledního překladu, RAM aplikace a enginu. |
| Hlas | Podrž 🎤, mluv, pusť a text se vloží do pole. NVIDIA **Canary 1B v2** (int8, ONNX) přes `transcribe-rs`, stejný stack jako Handy, běží na CPU. Model (~1 GB) a `onnxruntime.dll` se stáhnou při prvním zapnutí. Jazyk řeči se vybírá vedle mikrofonu. |
| Notifikace | Systémová bublina Windows po dokončení překladu (volitelně jen když je Txyne na pozadí). |

Data: `%LOCALAPPDATA%\Txyne\` (engine, models, voice), konfigurace: `%APPDATA%\Txyne\config.toml`.

## Sestavení
Na Windows: [rustup](https://rustup.rs) a potom
```
cargo build --release
```
Výsledek je `target\release\txyne.exe`. Křížové sestavení z Linuxu: `rustup target add x86_64-pc-windows-gnu`, mingw-w64 a `cargo build --release --target x86_64-pc-windows-gnu` (viz `.cargo/config.toml`).

## Struktura
```
src/main.rs      start, single-instance
src/app.rs       UI (Translate / Models / Settings, status bar, tray, hotkey)
src/llm.rs       OpenAI-kompatibilní klient (streaming, detekce jazyka, tk/s)
src/engine.rs    instalace a životní cyklus llama-server
src/models.rs    katalog, Hugging Face, stažené modely
src/hw.rs        test HW a odhad rychlosti
src/voice.rs     mikrofon (cpal) + Canary 1B v2
src/lang.rs      jazyky, rychlá detekce, chytrý pár
src/platform.rs  Windows: okno, výběr textu, toast, Job Object
```

## Fáze 2 (plán)
Překlad dokumentů (PDF, DOCX…), UI v DE a CZ, podepsání exe.

Licence: MIT

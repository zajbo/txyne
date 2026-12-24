<div align="center">

<img src="branding/default/logo.png" width="96" alt="Txyne">

# Txyne

### InterGalactic Multi-Purpose-Entity Know-It-All.
### Ví všechno → jako váš Tchyne

**Malý pomocník, který běží přímo ve vašem počítači. Zatím umí překládat, číst dokumenty a obrázky a převádět řeč na text.**
Označte text kdekoli, stiskněte **Ctrl+Alt+T** a přečtěte si překlad. Nic se neposílá na internet.

[**⬇ Stáhnout pro Windows**](https://github.com/zajbo/txyne/releases/latest) · [English](README.md) · [Logo a barvy firmy](docs/BRANDING.cs.md) · [Sestavení programu](docs/BUILD.cs.md)

<img src="docs/img/translate.png" width="760" alt="Txyne překládá češtinu do angličtiny">

</div>

---

## Co to je?

Txyne je jeden malý soubor (`txyne.exe`, asi 8 MB). Nic se neinstaluje, nepotřebujete Python ani Javu.
Překládá pomocí umělé inteligence, která běží **ve vašem počítači**. Vaše texty zůstávají soukromé a funguje to i bez internetu.

* ✍️ **Psaní, vkládání nebo mluvení** – klikněte na mikrofon, mluvte, klikněte znovu a text se objeví (čeština, slovenština, angličtina, němčina a další).
* 🔎 **Pozná jazyk** – zaškrtněte *Auto-detect*. Český text jde do angličtiny, všechno ostatní do češtiny (dvojici si nastavíte).
* ⌨️ **Jedna zkratka** – označte text v libovolném programu, stiskněte `Ctrl+Alt+T` a objeví se překlad.
* 📄 **Dokumenty a obrázky** – vložte soubor a Txyne přečte PDF, DOCX, ODT, EPUB, RTF, HTML, TXT, MD, CSV, JSON, SRT/VTT a obrázky (PNG, JPG, WEBP, GIF, BMP), a přeloží text. Skeny čte vizuální model (viz níže).
* 🔔 **Upozornění**, až bude dlouhý překlad hotový.
* 🧠 **Pomůže vybrat model** – změří váš počítač a doporučí nejlepší bezplatné překladové modely.
* 📊 **Stavový řádek** – použitý model, rychlost, volná paměť a čas posledního překladu.
* ⬆ **Aktualizace po součástech** v záložce *About*: program, engine llama.cpp i hlasový model mají každý své tlačítko.

## Instalace (3 minuty, bez odborných znalostí)

1. Otevřete [**stránku Releases**](https://github.com/zajbo/txyne/releases/latest) a stáhněte **`txyne.exe`**.
2. Dejte ho do libovolné složky (třeba `Dokumenty\Txyne`) a dvakrát na něj klikněte.
   Windows může ukázat modré varování *„Počítač byl chráněn“*, protože soubor ještě není digitálně podepsaný. Klikněte na **Další informace → Přesto spustit**.
3. **Jen pokud chcete běžet lokální model na svém počítači:** v záložce **Settings** klikněte na **Install engine** a počkejte, až se objeví *installed* (asi 30 MB).
4. **Stažení modelu** (jen pro lokální engine), v záložce **Models**:
   * Klikněte na **Test this computer**, vyberte jeden z navržených modelů a klikněte na **Download**.
   * Nebo vložte název z Hugging Face do pole **Download any model from Hugging Face**. Pole je předvyplněné na `tencent/Hy-MT3-7B-GGUF:Q4_K_M`, stačí tedy kliknout na **Download**.
   * Větší je lepší, ale pomalejší: `tencent/Hy-MT3-30B-A3B-GGUF:Q4_K_M` (asi 19,5 GB, potřebuje víc RAM).
   * **Složka:** tlačítkem **Select Folder** můžete sdílet jednu složku modelů s dalšími aplikacemi (např. LM Studio).
5. Vraťte se na **Translate**, napište větu a stiskněte **Ctrl+Enter**. Hotovo! 🎉

> Máte už **Ollamu** nebo **LM Studio**? V *Settings* zvolte *API endpoint* a vložte jeho adresu. Kroky 3 a 4 pak nejsou potřeba.

## Běžné používání

| Chci… | Postup |
|---|---|
| Přeložit napsaný text | Napsat vlevo, stisknout **Ctrl+Enter** |
| Přeložit text z jiného programu | Označit ho tam, stisknout **Ctrl+Alt+T** |
| Mluvit místo psaní | Kliknout na **🎤 Click to talk**, mluvit, kliknout znovu |
| Vybrat cílový jazyk | Seznam vedle šipek (*Smart* = automaticky) |
| Přečíst text z obrázku nebo skenu | Vložit soubor, nebo ho vybrat ze seznamu. Čte ho **model OCR/Vision** |
| Schovat okno | **Esc** (okno se minimalizuje). Ukončení: zavřít okno nebo ikona v liště |

## Dokumenty, obrázky a skeny

* **Formáty:** PDF, DOCX, ODT, EPUB, RTF, HTML, TXT, MD, CSV, JSON, SRT, VTT a obrázky PNG, JPG, WEBP, GIF, BMP (každý až 15 MB).
* **Text se čte přímo** z dokumentů s textovou vrstvou. Soubory bez textu (skeny, fotky) jdou do **modelu OCR/Vision**.
* **Naskenovaná PDF:** každá stránka s obrázkem se přečte vizuálním modelem v pořadí stránek. Tabulky zůstanou tabulkami (Markdown).
* **PDF s rozložením (volitelné):** nainstalujte **BabelDOC** v *About → PDF with layout (BabelDOC) → Install*. Přeloží PDF a zachová obrázky, tabulky a sloupce. Když přetáhnete PDF bez něj, Txyne se na instalaci zeptá. Vypnete ho v *Settings → PDF translation*. Skeny jdou dál do modelu OCR/Vision. Překlad použije model, který jste zvolili.
* **Výběr modelu:** v *Settings → Translation engine → OCR/Vision Model*, nebo v rozbalovacím seznamu vlevo od **Translate**. Prázdné pole znamená „stejný jako překladový model“, což funguje jen tehdy, když model umí vidět obrázky.
* **Lokální engine:** model OCR potřebuje svůj vision projector (soubor `mmproj`). Txyne ho stáhne spolu s modelem. Doporučené: `ornith-ai/Ornith-1.5-9B-GGUF:Q4_K_M` nebo `empero-ai/Qwythos-9B-v2-GGUF:Q4_K_M`. Modely jen pro text (např. Hy-MT3) obrázky nečtou.
* **Omezení:** text nakreslený jako vektorová grafika bez textové vrstvy, skeny ve formátu CCITT a JPEG 2000 se nečtou. PDF s částí textu a částí skenů se čte jen podle textové vrstvy; obrázky se použijí, jen když PDF žádný text neobsahuje.
* **Nastavení:** prompt pro OCR a časový limit (výchozí 5000 s; první spuštění velkého lokálního modelu může být pomalé) jsou v *Settings → Generation* a *Translation engine*.

## Aktualizace a návrat zpět

Otevřete **About** → *Components and updates*. Každá součást, kterou jde aktualizovat zvlášť, má své tlačítko:

* **Txyne** – při nové verzi tlačítko ukáže **⬆ Update to 1.2.3** a Txyne se restartuje v nové verzi. Když se vám nelíbí, tlačítko pak ukáže **↩ Rollback to 1.2.2**.
* **llama.cpp** – **Check** zjistí, jestli je novější engine, **⬆ Update to bXXXX** ho nainstaluje.
* **Hlasový model** – **Check** porovná vaši kopii s Hugging Face, **⬆ Update** stáhne aktuální soubory.

Ostatní knihovny jsou součástí programu a aktualizují se spolu s ním.

## Hlasové modely (řeč na text)

Txyne převádí řeč na text. Výchozí model (Parakeet v3) umí češtinu a dalších 24 evropských jazyků, takže obvykle nic měnit nemusíte. Jiný model můžete vybrat v **Settings → Voice input → Voice model**.

**Důležité:** název modelu vždy pište **s koncovkou `@onnx-asr-v0.13`**, například `istupakov/parakeet-tdt-0.6b-v3-onnx@onnx-asr-v0.13`. Bez ní se nic nerozpozná.

Fungují jen modely z [huggingface.co/istupakov](https://huggingface.co/istupakov?search_models=onnx), jejichž název obsahuje **canary** nebo **parakeet-tdt**. Whisper a modely GGUF nefungují.

## Vaše data

Vše je v jedné složce: `%LOCALAPPDATA%\Txyne` (nastavení `config.toml`, log `txyne.log`, engine, modely, hlas). Log otevřete v *About → Log*. Smažete ji a po programu nic nezůstane. Texty se nikam neposílají. Internet se používá jen ke stažení modelů a enginu a ke kontrole aktualizací.

BabelDOC (volitelné) je v `%LOCALAPPDATA%\Txyne\babeldoc` (vlastní Python a balíček). Jeho model rozložení a fonty jsou v `%USERPROFILE%\.cache\babeldoc`, tedy mimo složku Txyne. Odstraníte ho i s nimi v *About → PDF with layout (BabelDOC) → Remove*. Pokud smažete jen složku Txyne, složka `.cache\babeldoc` zůstane.

## Pro firmu: vlastní jméno, logo a barva

Všechno uděláte na webu GitHubu, nic se neinstaluje. Zabere to asi 15 minut.

**Co potřebujete:** účet na GitHubu s přístupem k tomuto repozitáři a logo jako **čtvercové PNG s průhledným pozadím** (aspoň 256 × 256 px).

1. **Vytvořte složku.** Na stránce repozitáře otevřete složku **branding** → **Add file → Create new file**. Do políčka pro název napište `moje-firma/brand.toml` (lomítko vytvoří složku `moje-firma`; jen malá písmena a pomlčky).
2. **Vyplňte nastavení.** Vložte tento text a přepište, co je v uvozovkách:
   ```toml
   name    = "Moje firma"            # nahoře v okně, v titulku a v liště
   tagline = "InterGalactic Multi-Purpose-Entity Know-It-All. (Just like your tchyne)"  # v About
   accent  = "#F53D05"               # hlavní barva tlačítek (# a 6 znaků)
   vendor  = "Prepared for Moje firma"  # nepovinný řádek v About, může zůstat ""
   website = "https://www.example.com"
   ```
   Klikněte na **Commit changes** (zelené tlačítko) a znovu **Commit changes**.
3. **Nahrajte logo.** Otevřete novou složku `branding/moje-firma` → **Add file → Upload files** → přetáhněte logo. Soubor se **musí jmenovat `logo.png`** (přejmenujte ho předem v počítači). Klikněte na **Commit changes**.
4. **Sestavte svou verzi.** Otevřete záložku **Actions** → vlevo **Build Windows exe** → vpravo šedé **Run workflow**. Do *Branding folder* napište `moje-firma` → zelené **Run workflow**.
5. **Počkejte 5–10 minut**, až se žluté kolečko změní na zelenou fajfku ✅ (červený ❌ znamená chybu, pošlete screenshot vývojáři).
6. **Stáhněte.** Klikněte na dokončený běh, sjeďte dolů k **Artifacts** a klikněte na **txyne-win64-moje-firma**. Rozbalte ZIP, uvnitř je váš `txyne.exe`.

Logo se ukáže na začátku řádku se záložkami a v *About*, ikona okna, hlavního panelu a lišty zůstává „T“ Txyne. Další tipy: [docs/BRANDING.cs.md](docs/BRANDING.cs.md).

> Pokud je repozitář veřejný, jsou veřejné i nahrané soubory. Pro logo zákazníka použijte soukromý repozitář.

## Sestavení vlastního programu

Návod krok za krokem přímo na GitHubu, bez instalace čehokoli: [docs/BUILD.cs.md](docs/BUILD.cs.md).

## Licence

[MIT](LICENSE) – zdarma pro osobní i firemní použití.

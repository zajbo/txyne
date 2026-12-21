<div align="center">

<img src="branding/default/logo.png" width="96" alt="Txyne">

# Txyne

### InterGalactic Multi-Purpose-Entity Know-It-All. (Just like your tchyne)

**Malý pomocník, který běží přímo ve vašem počítači. Zatím umí překládat a převádět řeč na text.**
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
* 🔔 **Upozornění**, až bude dlouhý překlad hotový.
* 🧠 **Pomůže vybrat model** – změří váš počítač a doporučí nejlepší bezplatné překladové modely.
* 📊 **Stavový řádek** – použitý model, rychlost, volná paměť a čas posledního překladu.
* ⬆ **Aktualizace po součástech** v záložce *About*: program, engine llama.cpp i hlasový model mají každý své tlačítko.

## Instalace (3 minuty, bez odborných znalostí)

1. Otevřete [**stránku Releases**](https://github.com/zajbo/txyne/releases/latest) a stáhněte **`txyne.exe`**.
2. Dejte ho do libovolné složky (třeba `Dokumenty\Txyne`) a dvakrát na něj klikněte.
   Windows může ukázat modré varování *„Počítač byl chráněn“*, protože soubor ještě není digitálně podepsaný. Klikněte na **Další informace → Přesto spustit**.
3. V programu otevřete záložku **Settings** → **Install engine**. Počkejte, až se objeví *installed* (asi 30 MB).
4. Otevřete záložku **Models** → **Test this computer**. Za chvíli se ukážou až tři modely vhodné pro váš počítač. U jednoho klikněte na **Download** a počkejte (malé modely minuty, velké déle).
   Chcete konkrétní model? Vložte jeho celý název z Hugging Face, např. `tencent/Hy-MT3-7B-GGUF`, do pole **Download any model from Hugging Face** (pro jinou kvantizaci přidejte `:Q8_0`).
   Pole je předvyplněné na **`tencent/Hy-MT3-7B-GGUF:Q4_K_M`**, stačí tedy kliknout na **Download**. Větší **`tencent/Hy-MT3-30B-A3B-GGUF:Q4_K_M`** (asi 19,5 GB, potřebuje víc RAM a je pomalejší) doporučujeme kvůli kvalitě; nápověda pod polem ji vyplní.
   **Složka modelů:** pole **Folder** ukazuje, kde se ukládají `.gguf` soubory. Tlačítkem **Select Folder** můžete sdílet jednu složku s dalšími aplikacemi (např. LM Studio) a nestahovat stejný model dvakrát. Prázdné pole = výchozí `%LOCALAPPDATA%\Txyne\models`.
   **Velikost kontextu** (Settings → lokální model): posuvník jde až do délky kontextu, na kterou byl vybraný model trénovaný, a čte se ze souboru modelu. Číslo vedle něj přijme libovolnou hodnotu, takže můžete zadat větší; s kontextem roste paměť.
5. Vraťte se na **Translate**, napište větu a stiskněte **Ctrl+Enter**. Hotovo! 🎉

> Máte už **Ollamu** nebo **LM Studio**? V *Settings* zvolte *API endpoint* a vložte jeho adresu. Kroky 3 a 4 přeskočíte.

## Běžné používání

| Chci… | Postup |
|---|---|
| Přeložit napsaný text | Napsat vlevo, stisknout **Ctrl+Enter** |
| Přeložit text z jiného programu | Označit ho tam, stisknout **Ctrl+Alt+T** |
| Mluvit místo psaní | Kliknout na **🎤 Click to talk**, mluvit, kliknout znovu |
| Vybrat cílový jazyk | Seznam vedle šipek (*Smart* = automaticky) |
| Schovat okno | **Esc**. Ukončení: zavřít okno nebo ikona v liště |

## Aktualizace a návrat zpět

Otevřete **About** → *Components and updates*. Každá součást, kterou jde aktualizovat zvlášť, má své tlačítko:

* **Txyne** – při nové verzi tlačítko ukáže **⬆ Update to 1.2.3** a Txyne se restartuje v nové verzi. Když se vám nelíbí, tlačítko pak ukáže **↩ Rollback to 1.2.2**.
* **llama.cpp** – **Check** zjistí, jestli je novější engine, **⬆ Update to bXXXX** ho nainstaluje.
* **Hlasový model** – **Check** porovná vaši kopii s Hugging Face, **⬆ Update** stáhne aktuální soubory.

Ostatní knihovny jsou součástí programu a aktualizují se spolu s ním.

## Hlasové modely (řeč na text)

Txyne převádí řeč na text modelem, který si vyberete v **Settings → Voice input → Voice model**. Výchozí model (Parakeet v3) umí češtinu a dalších 24 evropských jazyků, nemusíte nic měnit.

**Důležité:** název modelu pište **včetně koncovky `@onnx-asr-v0.13`**. Bez ní Txyne stáhne novější verzi modelu, kterou zatím neumí přečíst, a nic se nerozpozná.

Modely, které fungují (zkopírujte celý řádek):

| Model | Jazyky |
|---|---|
| `istupakov/parakeet-tdt-0.6b-v3-onnx@onnx-asr-v0.13` (výchozí) | čeština, slovenština, angličtina, němčina, polština a dalších 20 evropských, rychlý |
| `istupakov/canary-1b-v2-onnx@onnx-asr-v0.13` | stejných 25 evropských jazyků, větší a pomalejší (zatím se ladí) |
| `istupakov/parakeet-tdt-0.6b-v2-onnx@onnx-asr-v0.13` | jen angličtina, velmi rychlý |
| `istupakov/canary-1b-flash-onnx@onnx-asr-v0.13` | angličtina, němčina, španělština, francouzština |
| `istupakov/canary-180m-flash-onnx@onnx-asr-v0.13` | angličtina, němčina, španělština, francouzština, malý |

**Jak najít další modely na Hugging Face**

1. Otevřete [huggingface.co/istupakov](https://huggingface.co/istupakov?search_models=onnx) (autor, který modely převádí do formátu, kterému Txyne rozumí).
2. Fungují jen názvy s **canary** nebo **parakeet-tdt**. Whisper, GigaAM, parakeet-ctc a nic s koncovkou **GGUF** (to používá Handy) nefunguje.
3. Otevřete model, klikněte na **Files and versions** a v nabídce větví přepněte z *main* na **onnx-asr-v0.13**. Pokud tato verze existuje a vidíte soubory `encoder-model…onnx`, `decoder-model…onnx` nebo `decoder_joint-model…onnx` a `vocab.txt`, model bude fungovat.
4. Vložte ho do Txyne jako `autor/nazev-modelu@onnx-asr-v0.13`, klikněte na **Apply** a pak **Download**.

## Vaše data

Vše je ve dvou složkách: `%LOCALAPPDATA%\Txyne` (engine, modely) a `%APPDATA%\Txyne` (nastavení). Smažete je a po programu nic nezůstane. Texty se nikam neposílají. Internet se používá jen ke stažení modelů a enginu a ke kontrole aktualizací.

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

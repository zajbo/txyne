<div align="center">

<img src="branding/default/logo.png" width="96" alt="Txyne">

# Txyne

### Multi-Purpose-Entity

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

## Vaše data

Vše je ve dvou složkách: `%LOCALAPPDATA%\Txyne` (engine, modely) a `%APPDATA%\Txyne` (nastavení). Smažete je a po programu nic nezůstane. Texty se nikam neposílají. Internet se používá jen ke stažení modelů a enginu a ke kontrole aktualizací.

## Pro firmu: vlastní jméno, logo a barva

Všechno uděláte na webu GitHubu, nic se neinstaluje. Zabere to asi 15 minut.

**Co potřebujete:** účet na GitHubu s přístupem k tomuto repozitáři a logo jako **čtvercové PNG s průhledným pozadím** (aspoň 256 × 256 px).

1. **Vytvořte složku.** Na stránce repozitáře otevřete složku **branding** → **Add file → Create new file**. Do políčka pro název napište `moje-firma/brand.toml` (lomítko vytvoří složku `moje-firma`; jen malá písmena a pomlčky).
2. **Vyplňte nastavení.** Vložte tento text a přepište, co je v uvozovkách:
   ```toml
   name    = "Moje firma"            # nahoře v okně, v titulku a v liště
   tagline = "Multi-Purpose-Entity"  # v About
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

<div align="center">

<img src="branding/default/logo.png" width="96" alt="Txyne">

# Txyne

**Malý překladač, který běží přímo ve vašem počítači.**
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
* ⬆ **Aktualizace a návrat ke staré verzi** jedním tlačítkem v záložce *About*.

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

V záložce **About** se při nové verzi objeví tlačítko **⬆ New version 1.2.3**. Kliknete a Txyne se restartuje v nové verzi.
Pokud se vám nová verze nelíbí, stejné tlačítko pak bude **↩ Rollback to 1.2.2**. Jedno kliknutí a jste zpět.

## Vaše data

Vše je ve dvou složkách: `%LOCALAPPDATA%\Txyne` (engine, modely) a `%APPDATA%\Txyne` (nastavení). Smažete je a po programu nic nezůstane. Texty se nikam neposílají. Internet se používá jen ke stažení modelů a enginu a ke kontrole aktualizací.

## Pro firmu: vlastní logo a barvy

Txyne může nést **vaše** jméno, logo a barvu. Návod pro každého: [docs/BRANDING.cs.md](docs/BRANDING.cs.md).

## Sestavení vlastního programu

Návod krok za krokem přímo na GitHubu, bez instalace čehokoli: [docs/BUILD.cs.md](docs/BUILD.cs.md).

## Licence

[MIT](LICENSE) – zdarma pro osobní i firemní použití.

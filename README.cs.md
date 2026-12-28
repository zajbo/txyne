<div align="center">

<img src="branding/default/logo.png" width="96" alt="Logo Txyne">

# Txyne

### InterGalactic Multi-Purpose-Entity
### jako tvá Tchyne

**Překládejte text, dokumenty a obrázky přímo na svém počítači.**

[**⬇ Stáhnout pro Windows**](https://github.com/zajbo/txyne/releases/latest) · [English](README.md)

</div>

---

## Co můžete přeložit

* **Text:** napište nebo vložte text a stiskněte **Ctrl+Enter**. Nebo označte text v libovolném programu a stiskněte **Ctrl+Alt+T**.
* **Soubory:** přetáhněte Word (DOCX), OpenDocument (ODT), EPUB, PDF, webovou stránku (HTML) nebo titulky (SRT, VTT).
* **Obrázky a naskenovaná PDF:** zaškrtněte **Keep formatting in translated pictures**. Text na obrázku se přeloží a obrázek si zachová svůj vzhled.
* **Více souborů najednou:** přetáhněte je do okna a stiskněte **Translate all**. Txyne je překládá jeden po druhém.

## Jak začít

1. Na stránce Releases stáhněte soubor, jehož název začíná na `txyne-` a končí na `.exe`, například `txyne-0.7.1.exe`. Dvakrát na něj klikněte. Instalátor není potřeba.
2. Otevřete **Settings** a klikněte na **⬇ Install engine**. Engine je malý pomocný program, který na vašem počítači provádí překlad. Stačí ho nainstalovat jednou.
3. Otevřete **Models**. Model je velký soubor, který umí překládat. Pole **Download any model from Hugging Face** už obsahuje dobrý model: `tencent/Hy-MT3-7B-GGUF:Q4_K_M`. Klikněte na **⬇ Download**. Soubor má asi 5 GB, zkontrolujte tedy, že máte volné místo na disku, a počítejte s čekáním. Až se stáhne, Txyne ho použije, pokud je první. Jinak u něj v seznamu klikněte na **Use**.
4. Napište text nebo přetáhněte soubor a stiskněte **Translate**.

## Dobré vědět

* Pokud použijete model na vašem počítači, váš text zůstane na vašem počítači.
* PDF, které má skutečný text, se přeloží jako text. Text uvnitř jeho obrázků zatím nepřekládáme.

Více: [Sestavení vlastní verze](docs/BUILD.md) · [Branding pro vaši firmu](docs/BRANDING.md)

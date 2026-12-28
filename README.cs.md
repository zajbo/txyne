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
3. Otevřete **Models**. Model je velký soubor, který umí překládat. Pole **Download any model from Hugging Face** už obsahuje dobrý model: `tencent/Hy-MT3-7B-GGUF:Q4_K_M`. Klikněte na **⬇ Download**. Soubor má asi 5 GB, zkontrolujte tedy, že máte volné místo na disku, a počítejte s čekáním. Až se stáhne, Txyne ho použije sám, pokud zatím žádný model nemáte. Jinak u něj v seznamu klikněte na **Use**.
4. Napište text nebo přetáhněte soubor a stiskněte **Translate**.

## Volitelné doplňky

* **Obrázky a skeny:** v **Models**, v řádku **Recommended for OCR**, klikněte na `ornith-ai/Ornith-1.5-9B-GGUF:Q4_K_M` a potom na **⬇ Download**. V **Settings** ho pak vyberte u **OCR/Vision Model**.
* **PDF se zachovaným rozložením:** v **About** klikněte u řádku BabelDOC na **⬇ Install**.

## Kolik místa na disku

| Co | K čemu je to | Velikost | Potřeba pro |
|---|---|---|---|
| Program Txyne | samotná aplikace | 29 MB (EXE) | vše |
| Engine | spouští modely | 28 MB ke stažení (ZIP) | vše |
| Překladový model (Hy-MT3 7B) | překládá text | 5,2 GB | vše |
| Model pro obrázky (Ornith 9B, s projektorem) | čte text z obrázků a skenů | 6,7 GB | obrázky a skeny |
| BabelDOC | zachová rozložení PDF | asi 1,1 GB na disku | PDF s rozložením |

Nechte volného místa:

* **Jen text:** modely zabírají asi 5,2 GB, nechte tedy **6 GB** volných.
* **Text, obrázky a skeny:** asi 12 GB, nechte **13 GB** volných.
* **Vše včetně rozložení PDF:** asi 13 GB, nechte **14 GB** volných.

Velikosti jsou z velikostí souborů na Hugging Face a GitHubu. BabelDOC jsme měřili na Linuxu, na Windows se jeho velikost může lišit.

## Dobré vědět

* Pokud použijete model na vašem počítači, váš text zůstane na vašem počítači.
* **PDF s textem** (text v něm označíte myší) se přeloží jako text. Obrázky uvnitř něj zůstanou beze změny. Chcete-li jeden přeložit, vyjměte obrázek z PDF, přetáhněte ho do Txyne a stiskněte **Translate**.
* **Naskenovaná PDF** (každá stránka je obrázek) se přeloží stránku po stránce. Zaškrtněte **Keep formatting in translated pictures**, aby zůstal zachován vzhled stránek.

Více: [Sestavení vlastní verze](docs/BUILD.md) · [Branding pro vaši firmu](docs/BRANDING.md)

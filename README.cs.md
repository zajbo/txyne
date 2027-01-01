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

* **Text:** napište, vložte nebo nadiktujte a stiskněte **Ctrl+Enter**. Nebo označte text v jakémkoli programu a stiskněte **Ctrl+Alt+T**.
* **Soubory:** přetáhněte Word (DOCX), OpenDocument (ODT), EPUB, PDF, webovou stránku (HTML), titulky (SRT, VTT) a další.
* **Obrázky:** udělejte snímek obrazovky (klávesa Windows + Shift + S) a v Txyne stiskněte **Ctrl+V**. Obrázek se přidá do seznamu souborů jako přetažený soubor.
* **Obrázky a naskenovaná PDF:** zaškrtněte **Keep formatting in translated pictures**. Text na obrázku se přeloží a obrázek si zachová svůj vzhled. Txyne ukazuje, na kterém řádku právě je, například „line 12 of 40“.
* **Více souborů najednou:** přetáhněte je do okna a stiskněte **Translate all**. Txyne je překládá jeden po druhém.
* **Průběh:** každý soubor ukazuje, co právě dělá. Po dokončení ukáže, jak dlouho to trvalo. Když jsou všechny hotové, Translate all se spustí znovu. Stop vrátí soubor do stavu Ready, bez částečného textu.

## Jak začít

1. Na stránce Releases stáhněte soubor, jehož název začíná na `txyne-` a končí na `.exe`, například `txyne-0.8.1.exe`. Dvakrát na něj klikněte. Instalátor není potřeba.
2. Otevřete **Models** a klikněte na **Download and Install all needed**. Nainstaluje se všechno, co Txyne potřebuje: engine (pomocný program, který překládá), BabelDOC (zachovává rozložení PDF), hlasové zadávání a dva výchozí modely. Txyne ukazuje, který krok právě běží, a má ukazatel průběhu. Chvíli to trvá, nechte proto počítač zapnutý. Co už je nainstalované, se přeskočí. Potřebujete asi 13 GB volného místa na disku, viz níže.
3. Napište text nebo přetáhněte soubor a stiskněte **Translate**.

Části můžete instalovat i jednotlivě: engine v **Settings**, BabelDOC v **About**, hlasové zadávání na záložce **Translate** a modely v **Models**.

## Volitelné doplňky

* **Další modely:** v **Models** můžete do pole **Download any model from Hugging Face** zadat název libovolného modelu z Hugging Face. U staženého modelu klikněte na **Use**, chcete-li ho použít.
* **Mluvení místo psaní:** na záložce **Translate** klikněte na **🎤 Enable voice input** a počkejte na stažení (asi 0,75 GB). Potom klikněte na **🎤 Click to talk**, mluvte a tlačítko znovu kliknutím zastavte.

## Kolik místa na disku

| Co | K čemu je to | Velikost | Potřeba pro |
|---|---|---|---|
| Program Txyne | samotná aplikace | 29 MB (EXE) | vše |
| Engine | spouští modely | 28 až 31 MB ke stažení (ZIP, verze pro procesor i grafickou kartu) | vše |
| Hlasové zadávání (model řeči a ONNX Runtime) | převádí řeč na text | asi 0,75 GB | hlasové zadávání |
| Překladový model (Hy-MT3 7B) | překládá text | 5,2 GB | vše |
| Model pro obrázky (Ornith 9B, s jeho částí pro obraz) | čte text z obrázků a skenů | 6,7 GB | obrázky a skeny |
| BabelDOC | zachová rozložení PDF | asi 1,1 GB na disku | PDF s rozložením |

Nechte volného místa:

* **Jen text:** modely zabírají asi 5,2 GB, nechte tedy **6 GB** volných.
* **Text a hlas:** asi 6 GB, nechte **7 GB** volných.
* **Text, obrázky a skeny:** asi 12 GB, nechte **13 GB** volných.
* **Vše (Download and Install all needed):** asi 13 GB, nechte **14 GB** volných.

Txyne před stažením zkontroluje volné místo. Když ho není dost, zastaví se a napíše, kolik chybí.

Velikosti jsou z velikostí souborů na Hugging Face a GitHubu. BabelDOC jsme měřili na Linuxu, na Windows se jeho velikost může lišit.

## Dobré vědět

* Pokud použijete model na vašem počítači, váš text zůstane na vašem počítači.
* **PDF s textem** (text v něm označíte myší) se přeloží jako text. Obrázky uvnitř něj zůstanou beze změny. Chcete-li jeden přeložit, vyjměte obrázek z PDF, přetáhněte ho do Txyne a stiskněte **Translate**.
* **Naskenovaná PDF** (každá stránka je obrázek) se přeloží stránku po stránce. Zaškrtněte **Keep formatting in translated pictures**, aby zůstal zachován vzhled stránek.

Více: [Sestavení vlastní verze](docs/BUILD.md) · [Branding pro vaši firmu](docs/BRANDING.md)

<div align="center">

<img src="branding/default/logo.png" width="96" alt="Txyne logo">

# Txyne

### InterGalactic Multi-Purpose-Entity
### like your Tchyne

**Translate text, documents and pictures on your own computer.**

[**⬇ Download for Windows**](https://github.com/zajbo/txyne/releases/latest) · [Čeština](README.cs.md)

</div>

---

## What you can translate

* **Text:** type, paste or speak, press **Ctrl+Enter**. Or select text in any program and press **Ctrl+Alt+T**.
* **Files:** drop in Word (DOCX), OpenDocument (ODT), EPUB, PDF, web pages (HTML), subtitles (SRT, VTT) and more.
* **Pictures and scanned PDFs:** tick **Keep formatting in translated pictures**. The text in the picture is translated, and the picture keeps its look.
* **Several files:** drop them in and press **Translate all**. Txyne translates them one after another.
* **Progress:** each file shows what it is doing. When it is done, it shows how long it took. When everything is done, Translate all runs again. Stop sets a file back to Ready, with no partial text.

## Getting started

1. On the Releases page, download the file that starts with `txyne-` and ends with `.exe`, for example `txyne-0.7.1.exe`. Double-click it. No installer is needed.
2. Open **Settings** and click **⬇ Install engine**. The engine is a small helper program that does the translating on your computer. You install it once.
3. Open **Models**. A model is the large file that knows how to translate. The box **Download any model from Hugging Face** already holds a good one, `tencent/Hy-MT3-7B-GGUF:Q4_K_M`. Click **⬇ Download**. The file is about 5 GB, so check you have that much free disk space and expect a wait. When it is ready, Txyne uses it on its own if you have no model yet. Otherwise, click **Use** next to it in the list.
4. Type text or drop a file in, then press **Translate**.

## Optional extras

* **Pictures and scans:** in **Models**, under **Recommended for OCR**, click `ornith-ai/Ornith-1.5-9B-GGUF:Q4_K_M`, then **⬇ Download**. In **Settings**, choose it under **OCR/Vision Model**.
* **PDFs that keep their layout:** in **About**, click **⬇ Install** on the BabelDOC row.
* **Speaking instead of typing:** on the **Translate** tab, click **🎤 Enable voice input** and wait for the download (about 0.75 GB). Then click **🎤 Click to talk**, speak, and click the button again to stop.

## Disk space

| What | Why | Size | Needed for |
|---|---|---|---|
| Txyne program | the app | 29 MB (EXE) | everything |
| Engine | runs the models | 28 MB download (ZIP) | everything |
| Voice input (speech model and ONNX Runtime) | turns speech into text | about 0.75 GB | voice input |
| Translation model (Hy-MT3 7B) | translates text | 5.2 GB | everything |
| Picture model (Ornith 9B) | reads text in pictures and scans | 6.7 GB | pictures and scans |
| BabelDOC | keeps the layout of PDFs | about 1.1 GB on disk | PDFs with layout |

Keep this much free space:

* **Text only:** about 5.2 GB of models, so keep **6 GB** free.
* **Text and voice:** about 6 GB, so keep **7 GB** free.
* **Text, pictures and scans:** about 12 GB, so keep **13 GB** free.
* **Everything, including PDF layout and voice:** about 14 GB, so keep **15 GB** free.

The sizes come from the file sizes on Hugging Face and GitHub. BabelDOC was measured on Linux, so its size on Windows may differ.

## Good to know

* With a model on your own computer, your text stays on your computer.
* **PDFs with text** (you can select the text with the mouse) are translated as text. Pictures inside them stay as they are. To translate one, cut the picture out of the PDF, drop it into Txyne and press **Translate**.
* **Scanned PDFs** (every page is a picture) are translated page by page. Tick **Keep formatting in translated pictures** to keep the look of the pages.

More: [Build it yourself](docs/BUILD.md) · [Branding for your company](docs/BRANDING.md)

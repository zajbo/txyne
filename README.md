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
* **Pictures:** take a screenshot (Windows key + Shift + S), then press **Ctrl+V** in Txyne. The picture goes into the file list like a dropped file.
* **Pictures and scanned PDFs:** tick **Keep formatting in translated pictures**. The text in the picture is translated, and the picture keeps its look. Txyne shows the line it is on, for example "line 12 of 40".
* **Several files:** drop them in and press **Translate all**. Txyne translates them one after another.
* **Progress:** each file shows what it is doing. When it is done, it shows how long it took. When everything is done, Translate all runs again. Stop sets a file back to Ready, with no partial text.

## Getting started

1. On the Releases page, download the file that starts with `txyne-` and ends with `.exe`, for example `txyne-0.8.1.exe`. Double-click it. No installer is needed.
2. Open **Models** and click **Download and Install all needed**. This installs everything Txyne needs: the engine (the helper program that does the translating), BabelDOC (keeps the layout of PDFs), voice input, and the two default models. Txyne shows which item it is on, with a progress bar. It takes a while, so leave the computer on. Items that are already installed are skipped. You need about 13 GB of free disk space, see below.
3. Type text or drop a file in, then press **Translate**.

You can also install the parts one by one: the engine in **Settings**, BabelDOC in **About**, voice input on the **Translate** tab, and models in **Models**.

## Optional extras

* **Other models:** in **Models**, the box **Download any model from Hugging Face** takes any model name from Hugging Face. Click **Use** next to a downloaded model to choose it.
* **Speaking instead of typing:** on the **Translate** tab, click **🎤 Enable voice input** and wait for the download (about 0.75 GB). Then click **🎤 Click to talk**, speak, and click the button again to stop.

## Disk space

| What | Why | Size | Needed for |
|---|---|---|---|
| Txyne program | the app | 29 MB (EXE) | everything |
| Engine | runs the models | 28 to 31 MB download (ZIP, CPU and GPU versions) | everything |
| Voice input (speech model and ONNX Runtime) | turns speech into text | about 0.75 GB | voice input |
| Translation model (Hy-MT3 7B) | translates text | 5.2 GB | everything |
| Picture model (Ornith 9B, with its vision part) | reads text in pictures and scans | 6.7 GB | pictures and scans |
| BabelDOC | keeps the layout of PDFs | about 1.1 GB on disk | PDFs with layout |

Keep this much free space:

* **Text only:** about 5.2 GB of models, so keep **6 GB** free.
* **Text and voice:** about 6 GB, so keep **7 GB** free.
* **Text, pictures and scans:** about 12 GB, so keep **13 GB** free.
* **Everything (Download and Install all needed):** about 13 GB, so keep **14 GB** free.

Txyne checks the free space before it downloads. If there is not enough, it stops and tells you how much is missing.

The sizes come from the file sizes on Hugging Face and GitHub. BabelDOC was measured on Linux, so its size on Windows may differ.

## Good to know

* With a model on your own computer, your text stays on your computer.
* **PDFs with text** (you can select the text with the mouse) are translated as text. Pictures inside them stay as they are. To translate one, cut the picture out of the PDF, drop it into Txyne and press **Translate**.
* **Scanned PDFs** (every page is a picture) are translated page by page. Tick **Keep formatting in translated pictures** to keep the look of the pages.

More: [Build it yourself](docs/BUILD.md) · [Branding for your company](docs/BRANDING.md)

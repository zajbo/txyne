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

* **Text:** type or paste it, then press **Ctrl+Enter**. Or select text in any program and press **Ctrl+Alt+T**.
* **Files:** drop in Word (DOCX), OpenDocument (ODT), EPUB, PDF, web pages (HTML) or subtitles (SRT, VTT).
* **Pictures and scanned PDFs:** tick **Keep formatting in translated pictures**. The text in the picture is translated, and the picture keeps its look.
* **Several files:** drop them in and press **Translate all**. Txyne translates them one after another.

## Getting started

1. On the Releases page, download the file that starts with `txyne-` and ends with `.exe`, for example `txyne-0.7.1.exe`. Double-click it. No installer is needed.
2. Open **Settings** and click **⬇ Install engine**. The engine is a small helper program that does the translating on your computer. You install it once.
3. Open **Models**. A model is the large file that knows how to translate. The box **Download any model from Hugging Face** already holds a good one, `tencent/Hy-MT3-7B-GGUF:Q4_K_M`. Click **⬇ Download**. The file is about 5 GB, so check you have that much free disk space and expect a wait. When it is ready, Txyne uses it if it is the first model. Otherwise, click **Use** next to it in the list.
4. Type text or drop a file in, then press **Translate**.

## Good to know

* With a model on your own computer, your text stays on your computer.
* A PDF that has real text in it is translated as text. Text inside its pictures is not translated yet.

More: [Build it yourself](docs/BUILD.md) · [Branding for your company](docs/BRANDING.md)

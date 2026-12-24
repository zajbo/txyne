<div align="center">

<img src="branding/default/logo.png" width="96" alt="Txyne logo">

# Txyne

### InterGalactic Multi-Purpose-Entity
### It knows it all → like your Tchyne

**A tiny helper that runs on your own computer. Today it translates, reads documents and images, and turns speech into text.**
Select text anywhere, press **Ctrl+Alt+T**, read the translation. Nothing is sent to the cloud.

[**⬇ Download for Windows**](https://github.com/zajbo/txyne/releases/latest) · [Čeština](README.cs.md) · [Branding for your company](docs/BRANDING.md) · [Build it yourself](docs/BUILD.md)

<img src="docs/img/translate.png" width="760" alt="Txyne translating Czech to English">

</div>

---

## What is it?

Txyne is one small file (`txyne.exe`, about 8 MB). No installer, no Python, no Java, no Node.
It translates text with an AI model that lives **on your PC**, so your texts stay private and it works offline.

* **Type, paste or speak** – click the microphone, talk, click again and your words appear as text (Czech, Slovak, English, German and more).
* **It knows the language** – tick *Auto-detect* and Txyne works out what you wrote. Czech text goes to English, everything else goes to Czech (you choose the pair).
* **One shortcut** – select text in any program, press `Ctrl+Alt+T`, the translation pops up.
* **A notification** tells you when a long translation is ready.
* **Documents and images** – drop a file in, Txyne reads PDF, DOCX, ODT, EPUB, RTF, HTML, TXT, MD, CSV, JSON, SRT/VTT and images (PNG, JPG, WEBP, GIF, BMP) and translates the text. Scans are read by a vision model (see below).
* **It helps you pick a model** – it measures your computer and suggests the best free translation models.
* **Status bar** – which model is used, speed (tokens per second), free memory, time of the last translation.
* **Updates per component** in *About*: the program, the llama.cpp engine and the speech model each have their own button.

## Install (3 minutes, no technical skills needed)

1. Open the [**Releases page**](https://github.com/zajbo/txyne/releases/latest) and download **`txyne.exe`**.
2. Put it in any folder (for example `Documents\Txyne`) and double-click it.
   Windows may show a blue warning *"Windows protected your PC"* because the file is not digitally signed yet. Click **More info → Run anyway**.
3. **Only if you want to run a local model on your PC:** open the **Settings** tab → **Install engine** and wait until it says *installed* (about 30 MB).
4. **Download a model** (only for the local engine), in the **Models** tab:
   * Click **Test this computer** and pick one of the suggested models, then click **Download**.
   * Or paste a Hugging Face name into **Download any model from Hugging Face**. The box is preset to `tencent/Hy-MT3-7B-GGUF:Q4_K_M`, so one click on **Download** is enough.
   * Bigger is better but slower: `tencent/Hy-MT3-30B-A3B-GGUF:Q4_K_M` (about 19.5 GB, needs more RAM).
   * **Folder:** use **Select Folder** to share one models folder with other apps (for example LM Studio).
5. Go back to **Translate**, type something and press **Ctrl+Enter**. Done! 🎉

> Already have **Ollama** or **LM Studio**? In *Settings* choose *API endpoint* and paste its address. Then steps 3 and 4 are not needed.

## Everyday use

| I want to… | Do this |
|---|---|
| Translate text I typed | Type it on the left, press **Ctrl+Enter** |
| Translate text from another program | Select it there, press **Ctrl+Alt+T** |
| Speak instead of typing | Click **🎤 Click to talk**, speak, click again |
| Pick the target language | Use the list next to the arrows (*Smart* = automatic) |
| Read text from a picture or scan | Drop the file in, or pick it from the list. It is read by the **OCR/Vision model** |
| Hide the window | Press **Esc** (the window is minimized). Quit from the tray icon (or just close the window) |

## Documents, images and scans

* **Formats:** PDF, DOCX, ODT, EPUB, RTF, HTML, TXT, MD, CSV, JSON, SRT, VTT, and images PNG, JPG, WEBP, GIF, BMP (up to 15 MB each).
* **Text is read directly** from documents with a text layer. Files with no text (scans, photos) go to the **OCR/Vision model**.
* **Scanned PDFs:** each page that holds a picture is read by the vision model, in page order. Tables stay tables (Markdown).
* **PDF with layout (optional):** install **BabelDOC** from *About → PDF with layout (BabelDOC) → Install*. It translates a PDF and keeps its pictures, tables and columns. Txyne asks you when you first drop a PDF without it. Turn it off in *Settings → PDF translation*. Scans still go to the OCR/Vision model. The translation uses the model you chose.
* **Choose the model** in *Settings → Translation engine → OCR/Vision Model*, or in the dropdown left of **Translate**. Empty means "same as translation model", which only works if that model can see images.
* **Local engine:** the OCR model needs its vision projector (`mmproj` file). Txyne downloads it together with the model. Recommended: `ornith-ai/Ornith-1.5-9B-GGUF:Q4_K_M` or `empero-ai/Qwythos-9B-v2-GGUF:Q4_K_M`. Text-only models (for example Hy-MT3) cannot read images.
* **Limits:** text drawn as vector graphics without a text layer, CCITT and JPEG 2000 scans are not read. A PDF that has some text and some scanned pages is read by the text layer only; the pictures are used only when the PDF has no text at all.
* **Settings:** the OCR prompt and the image timeout (default 5000 s, the first run of a large local model can be slow) are in *Settings → Generation* and *Translation engine*.

<table>
<tr>
<td><img src="docs/img/models.png" alt="Model suggestions"></td>
<td><img src="docs/img/about.png" alt="About and updates"></td>
</tr>
<tr>
<td align="center"><sub>Txyne measures your PC and suggests models</sub></td>
<td align="center"><sub>Components and their updates</sub></td>
</tr>
</table>

## Updating and going back

Open **About** → *Components and updates*. Each part that can be updated on its own has its own button:

* **Txyne** – when a new version exists the button says **⬆ Update to 1.2.3**; Txyne restarts in the new version. If you do not like it, the button then says **↩ Rollback to 1.2.2**.
* **llama.cpp** – **Check** looks for a newer engine build, **⬆ Update to bXXXX** installs it.
* **Speech model** – **Check** compares your copy with Hugging Face, **⬆ Update** downloads the current files.

The other libraries are built into the program and update together with it.

## Voice models (speech to text)

Txyne turns speech into text. The default model (Parakeet v3) works for Czech and 24 other European languages, so you usually do not need to change anything. You can pick another one in **Settings → Voice input → Voice model**.

**Important:** always type the model name **with the ending `@onnx-asr-v0.13`**, for example `istupakov/parakeet-tdt-0.6b-v3-onnx@onnx-asr-v0.13`. Without it nothing gets recognised.

Only models from [huggingface.co/istupakov](https://huggingface.co/istupakov?search_models=onnx) with the name **canary** or **parakeet-tdt** work. Whisper and GGUF models do not.

## Your data

Everything is stored in one folder: `%LOCALAPPDATA%\Txyne` (settings `config.toml`, log `txyne.log`, engine, models, voice). The log can be opened from *About → Log*. Delete it to remove all traces. Texts are never uploaded. The only internet traffic is downloading models/engine and checking for updates.

BabelDOC (optional) lives in `%LOCALAPPDATA%\Txyne\babeldoc` (its own Python and the package). Its layout model and fonts are kept in `%USERPROFILE%\.cache\babeldoc`, which is outside the Txyne folder. To remove both, use *About → PDF with layout (BabelDOC) → Remove*. Deleting only the Txyne folder leaves the `.cache\babeldoc` folder behind.

## For your company: your own name, logo and colour

You do everything on the GitHub website, nothing to install. It takes about 15 minutes.

**What you need:** a GitHub account with access to this repository, and your logo as a **square PNG with a transparent background** (at least 256 × 256 px).

1. **Create the folder.** On the repository page open the folder **branding** → **Add file → Create new file**. In the name box type `my-company/brand.toml` (the slash creates the folder `my-company`; use lowercase letters and dashes only).
2. **Fill in the settings.** Paste this and change the text in quotes:
   ```toml
   name    = "My Company"            # shown in the top bar, window title and tray
   tagline = "InterGalactic Multi-Purpose-Entity Know-It-All. (Just like your tchyne)"  # shown in About
   accent  = "#F53D05"               # main colour of buttons (# and 6 characters)
   vendor  = "Prepared for My Company"  # optional line in About, may stay ""
   website = "https://www.example.com"
   ```
   Click **Commit changes** (green button) → **Commit changes** again.
3. **Upload the logo.** Open the new folder `branding/my-company` → **Add file → Upload files** → drag in your logo. The file **must be called `logo.png`** (rename it on your computer first). Click **Commit changes**.
4. **Build your version.** Open the **Actions** tab → **Build Windows exe** (left) → **Run workflow** (grey button, right). In *Branding folder* type `my-company` → green **Run workflow**.
5. **Wait 5–10 minutes** until the yellow circle turns into a green tick ✅ (a red ❌ means an error; send a screenshot to the developer).
6. **Download.** Click the finished run, scroll down to **Artifacts** and click **txyne-win64-my-company**. Unzip it: inside is your `txyne.exe`.

Your logo appears at the start of the tab bar and in *About*; the window, taskbar and tray icon stays the Txyne "T". More tips: [docs/BRANDING.md](docs/BRANDING.md).

> If this repository is public, files you upload are public too. For a customer's logo use a private repository.

## Build it yourself

* Click-by-click guide using GitHub (no software to install): [docs/BUILD.md](docs/BUILD.md)
* Developers: `cargo build --release` (Rust 1.85+). Cross-compile from Linux: `cargo build --release --target x86_64-pc-windows-gnu`.

## Under the hood

Rust · [egui](https://github.com/emilk/egui) · [llama.cpp](https://github.com/ggml-org/llama.cpp) · [transcribe-rs](https://github.com/cjpais/transcribe-rs) with NVIDIA Parakeet TDT v3 by default (Canary 1B v2 is optional), or any Canary/Parakeet ONNX model you set in *Settings → Voice input* (same stack as [Handy](https://github.com/cjpais/Handy)) · ONNX Runtime · whatlang. The full list with versions is in the app (*About*).

## Roadmap

* Translate documents while keeping their layout (DOCX, PDF and others)
* Czech and German user interface
* Signed `exe` (no Windows warning)

## License

[MIT](LICENSE) – free for personal and commercial use.

<div align="center">

<img src="branding/default/logo.png" width="96" alt="Txyne logo">

# Txyne

**A tiny translator that runs on your own computer.**
Select text anywhere, press **Ctrl+Alt+T**, read the translation. Nothing is sent to the cloud.

[**⬇ Download for Windows**](https://github.com/zajbo/txyne/releases/latest) · [Čeština](README.cs.md) · [Branding for your company](docs/BRANDING.md) · [Build it yourself](docs/BUILD.md)

<img src="docs/img/translate.png" width="760" alt="Txyne translating Czech to English">

</div>

---

## What is it?

Txyne is one small file (`txyne.exe`, about 8 MB). No installer, no Python, no Java, no Node.
It translates text with an AI model that lives **on your PC**, so your texts stay private and it works offline.

* ✍️ **Type, paste or speak** – click the microphone, talk, click again and your words appear as text (Czech, Slovak, English, German and more).
* 🔎 **It knows the language** – tick *Auto-detect* and Txyne works out what you wrote. Czech text goes to English, everything else goes to Czech (you choose the pair).
* ⌨️ **One shortcut** – select text in any program, press `Ctrl+Alt+T`, the translation pops up.
* 🔔 **A notification** tells you when a long translation is ready.
* 🧠 **It helps you pick a model** – it measures your computer and suggests the best free translation models.
* 📊 **Status bar** – which model is used, speed (tokens per second), free memory, time of the last translation.
* ⬆ **Updates and rollback** with a single button in *About*.

## Install (3 minutes, no technical skills needed)

1. Open the [**Releases page**](https://github.com/zajbo/txyne/releases/latest) and download **`txyne.exe`**.
2. Put it in any folder (for example `Documents\Txyne`) and double-click it.
   Windows may show a blue warning *"Windows protected your PC"* because the file is not digitally signed yet. Click **More info → Run anyway**.
3. In the app open the **Settings** tab → **Install engine**. Wait until it says *installed* (about 30 MB).
4. Open the **Models** tab → **Test this computer**. After a moment Txyne shows up to three models that suit your computer. Click **Download** next to one of them and wait (small models take minutes, big ones longer).
   Want a specific model? Paste its full Hugging Face name, e.g. `tencent/Hy-MT3-7B-GGUF`, into **Download any model from Hugging Face** (add `:Q8_0` to pick a quantization).
5. Go back to **Translate**, type something and press **Ctrl+Enter**. Done! 🎉

> Already have **Ollama** or **LM Studio**? In *Settings* choose *API endpoint* and paste its address. You can skip steps 3 and 4.

## Everyday use

| I want to… | Do this |
|---|---|
| Translate text I typed | Type it on the left, press **Ctrl+Enter** |
| Translate text from another program | Select it there, press **Ctrl+Alt+T** |
| Speak instead of typing | Click **🎤 Click to talk**, speak, click again |
| Pick the target language | Use the list next to the arrows (*Smart* = automatic) |
| Hide the window | Press **Esc**. Quit from the tray icon (or just close the window) |

<table>
<tr>
<td><img src="docs/img/models.png" alt="Model suggestions"></td>
<td><img src="docs/img/about.png" alt="About and updates"></td>
</tr>
<tr>
<td align="center"><sub>Txyne measures your PC and suggests models</sub></td>
<td align="center"><sub>One button for updates and rollback</sub></td>
</tr>
</table>

## Updating and going back

Open **About**. When a new version exists, the button says **⬆ New version 1.2.3** – click it and Txyne restarts in the new version.
If you do not like it, the same button now says **↩ Rollback to 1.2.2**. One click and you are back.

## Your data

Everything is stored in two folders: `%LOCALAPPDATA%\Txyne` (engine, models) and `%APPDATA%\Txyne` (settings). Delete them to remove all traces. Texts are never uploaded. The only internet traffic is downloading models/engine and checking for updates.

## For your company: your logo and colours

Txyne can carry **your** name, logo and colour. Details (also for non-technical people): [docs/BRANDING.md](docs/BRANDING.md).

## Build it yourself

* Click-by-click guide using GitHub (no software to install): [docs/BUILD.md](docs/BUILD.md)
* Developers: `cargo build --release` (Rust 1.85+). Cross-compile from Linux: `cargo build --release --target x86_64-pc-windows-gnu`.

## Under the hood

Rust · [egui](https://github.com/emilk/egui) · [llama.cpp](https://github.com/ggml-org/llama.cpp) · [transcribe-rs](https://github.com/cjpais/transcribe-rs) with NVIDIA Canary 1B v2 by default, or any Canary/Parakeet ONNX model you set in *Settings → Voice input* (same stack as [Handy](https://github.com/cjpais/Handy)) · ONNX Runtime · whatlang. The full list with versions is in the app (*About*).

## Roadmap

* Translate PDF and DOCX files
* Czech and German user interface
* Signed `exe` (no Windows warning)

## License

[MIT](LICENSE) – free for personal and commercial use.

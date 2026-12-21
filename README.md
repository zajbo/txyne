<div align="center">

<img src="branding/default/logo.png" width="96" alt="Txyne logo">

# Txyne

### InterGalactic Multi-Purpose-Entity Know-It-All. (Just like your tchyne)

**A tiny helper that runs on your own computer. Today it translates and turns speech into text.**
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
* ⬆ **Updates per component** in *About*: the program, the llama.cpp engine and the speech model each have their own button.

## Install (3 minutes, no technical skills needed)

1. Open the [**Releases page**](https://github.com/zajbo/txyne/releases/latest) and download **`txyne.exe`**.
2. Put it in any folder (for example `Documents\Txyne`) and double-click it.
   Windows may show a blue warning *"Windows protected your PC"* because the file is not digitally signed yet. Click **More info → Run anyway**.
3. In the app open the **Settings** tab → **Install engine**. Wait until it says *installed* (about 30 MB).
4. Open the **Models** tab → **Test this computer**. After a moment Txyne shows up to three models that suit your computer. Click **Download** next to one of them and wait (small models take minutes, big ones longer).
   Want a specific model? Paste its full Hugging Face name, e.g. `tencent/Hy-MT3-7B-GGUF`, into **Download any model from Hugging Face** (add `:Q8_0` to pick a quantization).
   The box is preset to **`tencent/Hy-MT3-7B-GGUF:Q4_K_M`**, so one click on **Download** is enough. The larger **`tencent/Hy-MT3-30B-A3B-GGUF:Q4_K_M`** (about 19.5 GB, needs more RAM and is slower) is recommended for better quality; the hint under the box fills it in.
   **Models folder:** the **Folder** field shows where `.gguf` files are stored. Use **Select Folder** to share one folder with other apps (for example LM Studio) and avoid downloading the same model twice. Empty = the default `%LOCALAPPDATA%\Txyne\models`.
   **Context size** (Settings → Local model): the slider goes up to the context length the selected model was trained for, read from the model file. The number next to it accepts any value, so you can type a larger one; memory use grows with the context.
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

Txyne turns speech into text with a model you can choose in **Settings → Voice input → Voice model**. The default (Parakeet v3) works for Czech and 24 other European languages, you do not have to change anything.

**Important:** type the model name **including the ending `@onnx-asr-v0.13`**. Without it Txyne downloads a newer version of the model that it cannot read yet, and nothing gets recognised.

Models that work (copy the whole line):

| Model | Languages |
|---|---|
| `istupakov/parakeet-tdt-0.6b-v3-onnx@onnx-asr-v0.13` (default) | Czech, Slovak, English, German, Polish + 20 more European, fast |
| `istupakov/canary-1b-v2-onnx@onnx-asr-v0.13` | the same 25 European languages, bigger and slower (still being tested) |
| `istupakov/parakeet-tdt-0.6b-v2-onnx@onnx-asr-v0.13` | English only, very fast |
| `istupakov/canary-1b-flash-onnx@onnx-asr-v0.13` | English, German, Spanish, French |
| `istupakov/canary-180m-flash-onnx@onnx-asr-v0.13` | English, German, Spanish, French, small |

**How to find other models on Hugging Face**

1. Open [huggingface.co/istupakov](https://huggingface.co/istupakov?search_models=onnx) (the author who exports these models in the format Txyne understands).
2. Only names with **canary** or **parakeet-tdt** work. Whisper, GigaAM, parakeet-ctc and anything ending in **GGUF** (what Handy uses) do not.
3. Open the model, click **Files and versions** and switch the branch menu from *main* to **onnx-asr-v0.13**. If that version exists and you see `encoder-model…onnx`, `decoder-model…onnx` or `decoder_joint-model…onnx` and `vocab.txt`, the model will work.
4. Paste it into Txyne as `author/model-name@onnx-asr-v0.13`, click **Apply**, then **Download**.

## Your data

Everything is stored in two folders: `%LOCALAPPDATA%\Txyne` (engine, models) and `%APPDATA%\Txyne` (settings). Delete them to remove all traces. Texts are never uploaded. The only internet traffic is downloading models/engine and checking for updates.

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

* Translate PDF and DOCX files
* Czech and German user interface
* Signed `exe` (no Windows warning)

## License

[MIT](LICENSE) – free for personal and commercial use.

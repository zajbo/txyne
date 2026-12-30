# Builds the all-in-one package: txyne-<version>.exe plus the txyne-bundle folder, zipped.
# Run on Windows (GitHub Actions: .github/workflows/build.yml, input "bundle").
# The two base models (Hy-MT3, Ornith) are NOT in the package; the app downloads them on the Models tab.
#
# Usage: pwsh scripts/make-bundle.ps1 -Exe target\release\txyne.exe -Version 0.7.1 -Out dist
param(
    [Parameter(Mandatory = $true)][string]$Exe,
    [Parameter(Mandatory = $true)][string]$Version,
    [Parameter(Mandatory = $true)][string]$Out
)
$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"

# Must match the versions the app itself uses (src/engine.rs, src/voice.rs, src/babeldoc.rs).
$LlamaTag = "b13525"
$OrtVersion = "1.24.2"
$VoiceSpec = "istupakov/parakeet-tdt-0.6b-v3-onnx@onnx-asr-v0.13"
$VoiceRepo = "istupakov/parakeet-tdt-0.6b-v3-onnx"
$VoiceRev = "onnx-asr-v0.13"
$BabelVersion = "0.8.2"
$PyVersion = "3.12.10"

$stage = Join-Path $Out "stage"
$bundle = Join-Path $stage "txyne-bundle"
$work = Join-Path $Out "work"
Remove-Item -Recurse -Force $stage, $work -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $bundle, $work | Out-Null

function Get-File($url, $dest) {
    Write-Host "Downloading $url"
    Invoke-WebRequest -Uri $url -OutFile $dest -UseBasicParsing
}

# Copies a folder's contents to $to. Some zips nest the files in a folder, so the file is searched for.
function Unpack-Zip($zip, $to, $fileName) {
    $tmp = Join-Path $work ([IO.Path]::GetRandomFileName())
    Expand-Archive -Path $zip -DestinationPath $tmp -Force
    $hit = Get-ChildItem -Path $tmp -Recurse -Filter $fileName | Select-Object -First 1
    if (-not $hit) { throw "$fileName not found in $zip" }
    New-Item -ItemType Directory -Force $to | Out-Null
    Copy-Item -Path (Join-Path $hit.Directory.FullName "*") -Destination $to -Recurse -Force
}

# 1) The app itself, under its versioned name.
Copy-Item $Exe (Join-Path $stage "txyne-$Version.exe")

# 2) llama.cpp, CPU and Vulkan (GPU) builds, the same tag the app falls back to.
foreach ($tag in @("cpu", "vulkan")) {
    $zip = Join-Path $work "llama-$tag.zip"
    Get-File "https://github.com/ggml-org/llama.cpp/releases/download/$LlamaTag/llama-$LlamaTag-bin-win-$tag-x64.zip" $zip
    $dest = Join-Path $bundle "engine\$tag"
    Unpack-Zip $zip $dest "llama-server.exe"
    Set-Content -Path (Join-Path $dest "VERSION") -Value $LlamaTag -NoNewline
}

# 3) ONNX Runtime library and the default speech model (int8, the files the app's plan picks).
$ortZip = Join-Path $work "ort.zip"
Get-File "https://github.com/microsoft/onnxruntime/releases/download/v$OrtVersion/onnxruntime-win-x64-$OrtVersion.zip" $ortZip
$voice = Join-Path $bundle "voice"
$ortTmp = Join-Path $work "ort"
Expand-Archive -Path $ortZip -DestinationPath $ortTmp -Force
$dll = Get-ChildItem -Path $ortTmp -Recurse -Filter "onnxruntime.dll" | Select-Object -First 1
New-Item -ItemType Directory -Force $voice | Out-Null
Copy-Item $dll.FullName (Join-Path $voice "onnxruntime.dll")

$model = Join-Path $voice "model"
New-Item -ItemType Directory -Force $model | Out-Null
$tree = Invoke-RestMethod -Uri "https://huggingface.co/api/models/$VoiceRepo/tree/$VoiceRev?recursive=true"
$have = @($tree | ForEach-Object { $_.path })
foreach ($f in @("vocab.txt", "encoder-model.int8.onnx", "decoder_joint-model.int8.onnx", "nemo128.onnx")) {
    if ($have -notcontains $f) { throw "$f missing in $VoiceRepo@$VoiceRev" }
    Get-File "https://huggingface.co/$VoiceRepo/resolve/$VoiceRev/$f" (Join-Path $model $f)
}
# The app marks nemo128.onnx as coming from the repo, not from its own URL.
Set-Content -Path (Join-Path $model "nemo128.from-repo") -Value ""
$rev = Invoke-RestMethod -Uri "https://huggingface.co/api/models/$VoiceRepo/revision/$VoiceRev"
# Same marker the app writes after a download: spec, newline, revision.
Set-Content -Path (Join-Path $model "txyne-complete") -Value "$VoiceSpec`n$($rev.sha)" -NoNewline

# 4) BabelDOC: embeddable Python with pip and BabelDOC, as the app's own installer makes it.
$py = Join-Path $bundle "babeldoc\python"
$pyZip = Join-Path $work "python.zip"
Get-File "https://www.python.org/ftp/python/$PyVersion/python-$PyVersion-embed-amd64.zip" $pyZip
New-Item -ItemType Directory -Force $py | Out-Null
Expand-Archive -Path $pyZip -DestinationPath $py -Force
$pth = Get-ChildItem -Path $py -Filter "*._pth" | Select-Object -First 1
$text = (Get-Content -Raw $pth.FullName).Replace("#import site", "import site")
if ($text -notmatch "Lib\\site-packages") { $text += "`nLib\site-packages`n" }
Set-Content -Path $pth.FullName -Value $text -NoNewline
$pyExe = Join-Path $py "python.exe"
Get-File "https://bootstrap.pypa.io/get-pip.py" (Join-Path $work "get-pip.py")
& $pyExe (Join-Path $work "get-pip.py") --no-warn-script-location
if ($LASTEXITCODE -ne 0) { throw "get-pip failed" }
& $pyExe -m pip install --no-warn-script-location --disable-pip-version-check "babeldoc==$BabelVersion"
if ($LASTEXITCODE -ne 0) { throw "pip install babeldoc failed" }
Set-Content -Path (Join-Path $bundle "babeldoc\VERSION") -Value $BabelVersion -NoNewline

# BabelDOC offline assets (layout model, fonts, tokenizer cache), so the first translation needs no download.
$assets = Join-Path $bundle "babeldoc-assets"
New-Item -ItemType Directory -Force $assets | Out-Null
& $pyExe -m babeldoc.main --generate-offline-assets $assets
if ($LASTEXITCODE -ne 0) { throw "generating BabelDOC offline assets failed" }
if (-not (Get-ChildItem $assets -Filter "*.zip")) { throw "no offline assets package was written" }

# 5) Licences and sources (BabelDOC is AGPL-3.0, so its source link must ship with it).
Copy-Item (Join-Path $PSScriptRoot "..\LICENSE") (Join-Path $stage "LICENSE") -ErrorAction SilentlyContinue
$notices = @"
Txyne $Version, all-in-one package

Included third-party components:
- BabelDOC $BabelVersion, AGPL-3.0. Source: https://github.com/funstory-ai/BabelDOC
  Its licence text is in babeldoc\python\Lib\site-packages\babeldoc-$BabelVersion.dist-info\licenses.
- llama.cpp $LlamaTag, MIT. Source: https://github.com/ggml-org/llama.cpp
- ONNX Runtime $OrtVersion, MIT. Source: https://github.com/microsoft/onnxruntime
- Parakeet TDT 0.6B v3 (ONNX export by istupakov), CC-BY-4.0.
  Model: https://huggingface.co/$VoiceRepo . Original: NVIDIA Parakeet TDT 0.6B v3.
- Python $PyVersion (embeddable), Python Software Foundation licence. Source: https://www.python.org

Not included: the translation model (tencent/Hy-MT3-7B-GGUF, Apache-2.0) and the vision model
(ornith-ai/Ornith-1.5-9B-GGUF, MIT). Txyne downloads them from Hugging Face.
"@
Set-Content -Path (Join-Path $bundle "NOTICES.txt") -Value $notices

# 6) One zip: the exe and the bundle folder. It must stay under GitHub's 2 GiB per-file limit.
Add-Type -AssemblyName System.IO.Compression.FileSystem
$zipPath = Join-Path $Out "txyne-all-$Version.zip"
Remove-Item $zipPath -ErrorAction SilentlyContinue
[IO.Compression.ZipFile]::CreateFromDirectory($stage, $zipPath, [IO.Compression.CompressionLevel]::NoCompression, $false)
$size = (Get-Item $zipPath).Length
$gib = [math]::Round($size / 1GB, 2)
Write-Host "Package: $zipPath, $gib GiB"
if ($size -ge 2GB) { throw "The package is $gib GiB; GitHub accepts files under 2 GiB" }
Remove-Item -Recurse -Force $work

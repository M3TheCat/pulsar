<p align="center">
  <img src="assets/pulsar.png" width="96" alt="Pulsar logo">
</p>

<h1 align="center">Pulsar</h1>

<p align="center">
  <b>One small Windows app for Claude Code, Codex and local Ollama models.</b><br>
  Rust + egui · no API key needed · ~12 MB single exe
</p>

<p align="center">
  <img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-3fa66b">
  <img alt="Platform: Windows" src="https://img.shields.io/badge/platform-Windows-0078D4">
  <img alt="Built with Rust" src="https://img.shields.io/badge/built%20with-Rust-000000?logo=rust">
</p>

<p align="center">
  <img src="docs/hero-dark.png" width="860" alt="Pulsar: chat with plan card, tool steps, table and code block">
</p>

---

## Why Pulsar?

A pulsar is a spinning star that flashes at a steady rhythm, which fits an app that keeps working and answering. The logo shows the star and the axis it spins around. Pulsar used to be called Leaf (and briefly Aster and Vega); on first start it copies your chats and settings from `%APPDATA%\Vega`, `%APPDATA%\Aster` or `%APPDATA%\Leaf`.


Claude Code and Codex are great, but they live in the terminal. Pulsar puts them, plus any local Ollama model, behind one chat window:

- 🔑 **Uses your subscription.** Claude Code and Codex run as hidden background processes with your Pro/Plus login, so you need no API key.
- 🦙 **Local models too.** Ollama is reached over its local API, or over the network if you set another address.
- ⚡ **Auto mode for every model.** Models edit files and run commands on their own. One click turns it off.
- 📊 **Usage at a glance.** Bars show your 5-hour and weekly limits, plus token counts per provider.
- 🧰 **One-click setup.** Pulsar installs Claude Code, Codex and Ollama for you.

## Features

| | |
|---|---|
| 📝 **Markdown** | Headings, **bold**, *italic*, lists, quotes, tables and clickable links |
| 🎨 **Code blocks** | Monospace blocks in one calm colour, with a language label and a copy button |
| 📎 **Attachments** | Add files and images with drag & drop, the **+** button or **Ctrl+V**, including screenshots and files copied in Explorer |
| 🔧 **Tool steps** | Each command or file edit folds open to show its output or a red/green diff |
| 🔀 **Parallel chats** | Several chats can run at the same time. A pulsing dot marks chats that are working, a green dot marks new replies |
| ↻ **Regenerate & edit** | Re-run the last answer, or edit an earlier message and continue from there |
| 🧭 **More agents** | Besides Claude Code, Codex and Ollama you can pick **Antigravity** (`agy`, Gemini models, weekly limit shown) and **OpenCode** (any provider or its free models) in the model menu. They are detected automatically when installed |
| 🪟 **Split view** | Two chat windows side by side, each with its own model (e.g. Claude and Codex, or Claude and a local model). The arrow under an answer sends it to the other window; *Weitergabe* does that automatically (A → B or back and forth, 1 to 5 rounds) so two models can review each other's work |
| ✅ **Plan card** | When Claude Code or Codex make a to-do list for a bigger job, it shows as a card in the chat: waiting steps (dashed circle), the current step (turning ring) and finished steps (check), updated live |
| ⭕ **Limit display** | Your Claude Code / Codex usage limit shows as a line around the chat box that fills up as you use more, or as a small ring next to the send button. Colour, which limit and a red warning at 90 % are set under *Darstellung* |
| 📌 **Rename & pin** | Double-click a chat (or right-click → *Umbenennen*) to rename it; *Anheften* keeps important chats at the top of the sidebar |
| 🔍 **Search** | Searches chat titles and contents from the sidebar |
| 📤 **Export** | Right-click a chat and choose *Als Markdown exportieren* |
| 🔔 **Notifications** | A Windows toast appears when a reply finishes while Pulsar is in the background |
| 🦙 **Local model manager** | Download models from a built-in catalogue (Qwen 4, Qwen 3.8, Qwen 3, Gemma 3, Llama, DeepSeek R1, GPT-OSS, Mistral) or any Ollama / Hugging Face name, with progress and cancel |
| 🧮 **GPU / RAM placement** | Pulsar reads your VRAM and RAM and rates each model: fully on the GPU, split between GPU and RAM, or too big. Per model you can choose *Auto*, *All GPU*, *CPU only* or a GPU-layer slider. A bar shows the real split once a model is loaded |
| 🌗 **Themes** | Light, dark or follow Windows, with four text sizes |
| 🪟 **Transparency** | A slider from 0 to 100 % makes the window background see-through (text, bubbles and settings stay readable) |

## Screenshots

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/split-view.png" alt="Split view with two models side by side"><br>
      <b>Split view.</b> Two chats side by side, each with its own model. The arrow under an answer hands it to the other window, so two models can review each other's work.
    </td>
    <td width="50%" valign="top">
      <img src="docs/transparency.png" alt="Pulsar with a see-through window"><br>
      <b>See-through window.</b> A slider from 0 to 100 % fades the background. Text, bubbles and code blocks stay readable.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/light.png" alt="Pulsar in light mode"><br>
      <b>Light and dark.</b> Pick a theme or follow Windows. The line around the chat box fills up with your Claude Code / Codex usage limit.
    </td>
    <td width="50%" valign="top">
      <img src="docs/settings.png" alt="Appearance settings"><br>
      <b>Make it yours.</b> Text size, transparency, how and where the limit is shown, and its colour.
    </td>
  </tr>
</table>

## Getting started

1. Run `Pulsar-Setup-0.1.0.exe` (or build it yourself, see below). It installs Pulsar for your user without admin rights and adds it to the Start menu. From there you can pin it to the taskbar (right-click → *An Taskleiste anheften*).
2. Click **Pulsar einrichten** to install whatever is missing, or install it yourself:
   ```powershell
   npm i -g @anthropic-ai/claude-code @openai/codex
   winget install Ollama.Ollama
   ```
3. Go to **Settings → Konten → Anmelden** and sign in once to Claude and Codex.
4. Pick a model and a working folder at the bottom, then start chatting.

## Local models

Open **Settings → Lokale Modelle**. You don't need to start Ollama yourself: Pulsar starts it in the background when it is needed.

- The largest model of each family that fits completely into your graphics memory is marked **Empfohlen**.
- Models that don't fit into VRAM run partly from system RAM. This is slower, but still usable for MoE models like Qwen 4 (only 3B of 35B parameters are active per token).
- If you change a model's placement, Pulsar unloads it. The next message loads it again with the new setting (Ollama's `num_gpu` option).

## Build

You need [Rust](https://rustup.rs) with the MSVC toolchain and the Windows SDK (for `rc.exe`, which embeds the icon). The GNU toolchain needs MinGW (`windres`) instead.

```powershell
cargo build --release
```

The build writes `target/release/pulsar.exe`.

### Installer

The installer is built with [Inno Setup 6](https://jrsoftware.org/isinfo.php) (`winget install JRSoftware.InnoSetup`):

```powershell
& "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe" installer\pulsar.iss
```

It writes `installer/Output/Pulsar-Setup-0.1.0.exe`. The installer puts Pulsar in `%LOCALAPPDATA%\Programs\Pulsar`, adds a Start menu entry and an optional desktop icon, and registers an uninstaller under *Apps & Features*. Uninstalling keeps your chats in `%APPDATA%\Pulsar`.

The logo and icons are generated by `python assets/make_icon.py` (needs Pillow). Pulsar stores its data in `%APPDATA%\Pulsar\data.json`, and pasted images go to `%APPDATA%\Pulsar\paste`.

Developer switches:

| Command | Effect |
|---|---|
| `pulsar.exe --tab 3` | Opens the settings on the given page (3 = local models) |
| `pulsar.exe --pull <model>` | Downloads a model without a window, printing progress (works in debug builds, which have a console) |
| `pulsar.exe --ask <model> "<prompt>" [gpu-layers]` | Runs one Ollama chat through the normal backend and prints the answer and the real GPU/RAM split (debug builds) |
| `cargo test` | Unit tests (rate-limit parsing, base64, placement plan) |

## How it works

```
┌─────────── Pulsar (egui) ───────────┐
│  sidebar · chat view · composer     │
└──────┬──────────────┬───────────────┘
       │              │
 claude -p        codex exec        Ollama HTTP API
 stream-json      --json            /api/chat (stream)
 (hidden)         (hidden)          + optional PowerShell tool loop
```

| File | Purpose |
|---|---|
| `src/main.rs` | UI: sidebar, chat view, Markdown renderer, composer, settings |
| `src/backend.rs` | Runs the CLIs and Ollama, parses their streams, installer, notifications |
| `src/store.rs` | Saved data: chats, settings, usage |

## License

[MIT](LICENSE)

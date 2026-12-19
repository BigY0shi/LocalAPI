# LocalAPI v0.1.0

The first release: your AI subscriptions, served as an API.

## What's in it

- **Finds your AI agents**: Claude Code, Codex, Gemini, Qwen, OpenCode, Copilot CLI, Antigravity, Hermes Agent, plus Ollama and LM Studio. It shows each one's sign-in, memory files, skills and saved sessions.
- **One endpoint per agent** at `http://127.0.0.1:4141/<agent>/v1`, in OpenAI (`/chat/completions`) and Anthropic (`/messages`) style, with streaming and tool calls.
- **Live sessions** that keep each agent's memory, skills and history between requests.
- **Mastermind chat** (`/mastermind/v1`): every model answers, `@name` singles one out, and models can reply to each other. This comes with per-workspace consent and an audit trail, a receipt on every cross-model call, envelopes where no model grades its own work, and a local risk gate.
- **Quick switches** to turn endpoints on or off and choose who's in the Mastermind room.
- **Tailscale switch** to reach LocalAPI privately from your phone or laptop.
- Native Windows app and a web control panel.

## Install

1. Download `LocalAPI-v0.1.0-windows-x64.zip` below and unzip it.
2. Run `localapi.exe`. The app isn't code-signed yet, so Windows SmartScreen may ask you to confirm ("More info" → "Run anyway").
3. It scans your computer on first start. Point any OpenAI- or Anthropic-compatible app at the address shown for each agent.

The agents themselves must already be installed and signed in. LocalAPI uses your existing subscriptions; it doesn't include any.

Windows 10/11, 64-bit. A macOS app is planned for version 2.

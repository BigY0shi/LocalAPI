# LocalAPI

**Your AI subscriptions, served as an API.**

> **Use at your own risk.** LocalAPI is an unofficial, independent tool. Using it with an AI subscription may violate that provider's terms of service. See the [Disclaimer](#disclaimer).

Use your AI subscriptions (Claude Code, Codex, Gemini, Qwen, OpenCode, Copilot CLI, Antigravity, Hermes Agent) and local model servers (Ollama, LM Studio) from any app that expects an **OpenAI- or Anthropic-style API**.

LocalAPI scans your computer for AI command-line agents, gives each one its own endpoint, and talks to it through a **live, long-running session**, not a fresh headless run per request. Each agent keeps its own memory files, skills and session history.

[https://github.com/BigY0shi/LocalAPI/raw/main/docs/media/localapi-showcase.mp4
](https://github.com/user-attachments/assets/e38f95fe-0f46-433b-8bf3-4dda593d6d9b)
![LocalAPI](docs/media/localapi-poster.jpg)

## Download

Grab `LocalAPI-<version>-windows-x64.zip` from [Releases](https://github.com/BigY0shi/LocalAPI/releases), unzip it, and run `localapi.exe`. It scans your computer on first start. Windows 10 or 11 (64-bit); the AI agents you want to use must already be installed and signed in.

## Features

- **One endpoint per agent**: `http://127.0.0.1:4141/<agent>/v1`. Every endpoint answers both formats: `/v1/chat/completions` (OpenAI) and `/v1/messages` (Anthropic), with streaming and tool calls.
- **Live sessions**: Claude Code over `stream-json`; ACP agents (Gemini, Qwen, OpenCode, Copilot, Antigravity `agy`, Hermes, and Codex through the `codex-acp` adapter) over JSON-RPC; and local servers over their own OpenAI API. Follow-up requests go to the same process; you can start new, continue the last, or resume a saved session.
- **Mastermind**: `/mastermind/v1` (or model `mastermind`): every model in the room answers, `@name` singles one out, and models can reply to each other. Each workspace has:
  - consent you give per workspace, with an audit trail;
  - a cost receipt on every cross-model call;
  - schema-versioned envelopes, and models never grade their own work;
  - a risk gate that runs on your computer, masks secrets and e-mails, and blocks injections and destructive commands.
- **Quick switches**: turn any endpoint on or off, and choose which models sit in the Mastermind room, straight from the main page, the room, or the status page.
- **Native Windows app** (Rust + egui) and a **web control panel** at `/`: routing, API style, tokens, sign-ins, status and logs, with a dark, animated interface.
- **Tailscale switch** on the main page: shares LocalAPI privately with your own devices on its own HTTPS port (8443 by default), leaving anything else you already share untouched.
- **Keys**: an optional API key (Bearer or `x-api-key`), per-endpoint keys, and an admin key for the control panel. Without an admin key, the panel opens only on the computer itself; requests forwarded through Tailscale or a proxy count as other devices.

## Quick start

```python
from openai import OpenAI

client = OpenAI(base_url="http://127.0.0.1:4141/codex/v1", api_key="local")
reply = client.chat.completions.create(
    model="codex",
    messages=[{"role": "user", "content": "Pick up where we left off"}],
)
print(reply.choices[0].message.content)
```

## Build from source

Needs [Rust](https://rustup.rs) 1.81 or newer.

```sh
cargo build --release
target/release/localapi            # the app
target/release/localapi --serve    # headless server only (add --port 4141 to choose the port)
```

Settings are kept in `%APPDATA%\LocalAPI\config.json` (override with `LOCALAPI_CONFIG`).

## Tests

```sh
cargo test
```

Every backend is tested against fake CLI agents (`localapi-fake-agent`) and a mock model server. No real subscriptions are used.

## Roadmap

- macOS app (version 2)

## Disclaimer

**Independent project.** LocalAPI is an unofficial, independent tool. It is not affiliated with, endorsed, sponsored or approved by Anthropic, OpenAI, Google, GitHub, Microsoft, Nous Research, Tailscale or any other company, product or service named in this project or shown in its media. All product names, logos and trademarks are the property of their respective owners and are used for identification only.

**Terms of service.** Using LocalAPI to route, expose, share, automate or otherwise access an AI subscription, account, API or command-line tool may violate the terms of service, usage policies, acceptable-use policies or other agreements of that provider, and may result in rate limiting, suspension or termination of your account, loss of data, or other action by the provider. You are solely responsible for reading, understanding and complying with every agreement and law that applies to you before using LocalAPI.

**At your own risk.** LocalAPI is provided "as is" and "as available", without warranty of any kind, express or implied, including without limitation warranties of merchantability, fitness for a particular purpose, accuracy and non-infringement. To the maximum extent permitted by law, the authors and contributors shall not be liable for any claim, damages, account loss, charges, data loss or other liability, whether direct, indirect, incidental or consequential, arising from or in connection with LocalAPI or its use. By using LocalAPI, you acknowledge these risks and agree that you use it entirely at your own risk.

Features, results and timings shown in the showcase video are illustrative. Nothing here is legal advice.

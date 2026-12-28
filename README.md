# LocalAPI

**Your AI subscriptions, served as an API.**

> **Use at your own risk.** LocalAPI is an unofficial, independent tool. Using it with an AI subscription may violate that provider's terms of service. See the [Disclaimer](#disclaimer).

Use your AI subscriptions (Claude Code, Codex, Gemini, Qwen, OpenCode, Copilot CLI, Antigravity, Hermes Agent) and local model servers (Ollama, LM Studio) from any app that expects an **OpenAI- or Anthropic-style API**.

LocalAPI scans your computer for AI command-line agents, gives each one its own endpoint, and talks to it through a **live, long-running session**, not a fresh headless run per request. Each agent keeps its own memory files, skills and session history.

[https://github.com/BigY0shi/LocalAPI/raw/main/docs/media/localapi-showcase.mp4
](https://github.com/user-attachments/assets/e38f95fe-0f46-433b-8bf3-4dda593d6d9b)
![LocalAPI](docs/media/localapi-poster.jpg)

## Download

From [Releases](https://github.com/BigY0shi/LocalAPI/releases), either:

- **Installer**: run `LocalAPI-Setup-<version>.exe`. It installs LocalAPI for your Windows account (no administrator rights), with Start menu and desktop shortcuts and an entry in Settings → Apps to uninstall it. Running a newer setup updates it; your settings are kept.
- **Portable**: unzip `LocalAPI-<version>-windows-x64.zip` anywhere and run `localapi.exe`.

It scans your computer on first start. The app isn't code-signed yet, so SmartScreen may ask you to confirm ("More info" → "Run anyway"). Windows 10 or 11 (64-bit); the AI agents you want to use must already be installed and signed in.

## Features

- **One endpoint per agent**: `https://127.0.0.1:4141/<agent>/v1` (plain `http://` works on the same port). Every endpoint answers both formats: `/v1/chat/completions` (OpenAI) and `/v1/messages` (Anthropic), with streaming and tool calls.
- **Live sessions**: Claude Code over `stream-json`; ACP agents (Gemini, Qwen, OpenCode, Copilot, Antigravity `agy`, Hermes, and Codex through the `codex-acp` adapter) over JSON-RPC; and local servers over their own OpenAI API. Follow-up requests go to the same process; you can start new, continue the last, or resume a saved session.
- **Mastermind**: `/mastermind/v1` (or model `mastermind`): every model in the room answers, `@name` singles one out, and models can reply to each other. Each workspace has:
  - consent you give per workspace, with an audit trail;
  - a cost receipt on every cross-model call;
  - schema-versioned envelopes, and models never grade their own work;
  - a risk gate that runs on your computer, masks secrets and e-mails, and blocks injections and destructive commands.
- **Quick switches**: turn any endpoint on or off, and choose which models sit in the Mastermind room, straight from the main page, the room, or the status page.
- **Native Windows app** (Rust + egui) and a **web control panel** at `/`: routing, API style, tokens, sign-ins, status and logs, with a dark, animated interface.
- **HTTPS**: the same port answers HTTPS and plain HTTP. LocalAPI makes its own certificate on first start, or uses yours. See [HTTPS](#https).
- **Tailscale switch** on the main page: shares LocalAPI privately with your own devices on its own HTTPS port (8443 by default), leaving anything else you already share untouched.
- **API keys**: make as many named keys as you like (Settings → API keys). Each opens the endpoints you tick, the Mastermind room, or all of them; apps send it as a Bearer token or `x-api-key`. A missing or unknown key gets 401, a key used on an endpoint it doesn't open gets 403, and `/v1/models` lists only what the key opens. With no keys at all, every endpoint is open. After it's made, a key shows only its first characters; the admin key or a two-step code shows it again. Keys from older versions (the shared key and per-endpoint keys) become named keys automatically.
- **Admin key**: opens the control panel from other devices. It is shown once, when it's made; LocalAPI stores only its SHA-256 fingerprint, so a lost key is replaced, not recovered. Without an admin key, the panel opens only on the computer itself; requests forwarded through Tailscale or a proxy count as other devices.
- **Two-step codes**: set up an authenticator app (scan the QR code, confirm one code) to show API keys again with a 6-digit code instead of the admin key. Codes can't be reused, and five wrong tries pause showing keys for a minute.
- **System tray and startup** (Windows): a tray icon by the clock opens LocalAPI with a click; right-click it for the web panel or to quit. Settings → Window and startup can keep LocalAPI serving in the tray when you close or minimize the window, and start it when you sign in to Windows (straight into the tray if you like). Starting with Windows adds a `LocalAPI` entry to your account's startup list (`HKCU\Software\Microsoft\Windows\CurrentVersion\Run`); no administrator rights are needed. Opening LocalAPI while it's already running brings that window forward.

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

Plain `http://127.0.0.1:4141/codex/v1` works too, with no certificate setup.

## HTTPS

LocalAPI answers **HTTPS and plain HTTP on the same port**: `https://127.0.0.1:4141` and `http://127.0.0.1:4141` both work.

On first start it creates a small certificate authority on your computer, kept in `%APPDATA%\LocalAPI\tls\`, and uses it to sign a certificate for `localhost`, `127.0.0.1`, `::1` and your computer's name. Restarts reuse that authority, and the server certificate renews itself before it expires. Name constraints limit the authority to local and private names and addresses (`localhost`, `.local`, `.lan`, `.home.arpa`, `.internal`, `.ts.net`, and loopback, private, Tailscale and private IPv6 ranges). So even a copied key can't vouch for a public website. The private keys never leave that folder.

To make apps trust it:

- **Windows apps and browsers**: Settings → HTTPS → **Trust on this PC**. Windows asks you to confirm, then adds the certificate for your account only. This is the same as running `certutil -user -addstore Root "%APPDATA%\LocalAPI\tls\localapi-ca.pem"`.
- **Python**: `openai`, `anthropic` and `httpx` read `SSL_CERT_FILE`, and `requests` reads `REQUESTS_CA_BUNDLE`. Point it at `%APPDATA%\LocalAPI\tls\localapi-ca.pem`.
- **Node**: set `NODE_EXTRA_CA_CERTS` to that same file.
- **curl on Windows**: `curl --ssl-no-revoke --cacert "%APPDATA%\LocalAPI\tls\localapi-ca.pem" https://localhost:4141/health`. Windows' curl wants revocation details that local certificates don't have.

You can use your own certificate instead: set its PEM file and key file in Settings → HTTPS (`tls_cert_file` and `tls_key_file` in `config.json`). To answer plain HTTP only, switch HTTPS off (`"https": false`).

Over Tailscale, sharing already uses Tailscale's own trusted certificate (`https://your-pc.your-tailnet.ts.net:8443`), so other devices need no setup.

## Build from source

Needs [Rust](https://rustup.rs) 1.81 or newer.

```sh
cargo build --release
target/release/localapi            # the app
target/release/localapi --serve    # headless server only (add --port 4141 to choose the port)
target/release/localapi --tray     # start tucked away in the system tray
pwsh scripts/package.ps1           # the installer, portable zip and checksums, in release-assets/
```

Pushing a tag such as `v0.2.0` makes GitHub build the same files and attach them to that release.

Settings are kept in `%APPDATA%\LocalAPI\config.json` (override with `LOCALAPI_CONFIG`). Certificates are kept in `tls\` beside it (override with `LOCALAPI_TLS_DIR`).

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

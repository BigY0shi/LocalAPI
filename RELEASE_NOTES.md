# LocalAPI v0.2.0

Safer, easier to keep running, and now a regular Windows install.

## New

- **Installer**: `LocalAPI-Setup-v0.2.0.exe` installs LocalAPI for your Windows account (no administrator rights), adds Start menu and desktop shortcuts, and lists it in Settings → Apps with an uninstaller. Running a newer setup updates it in place. Your settings are kept.
- **System tray**: a tray icon by the clock opens LocalAPI with a click; right-click it for the web panel or to quit. Settings → Window and startup can keep LocalAPI serving in the tray when you close or minimize the window.
- **Start with Windows**: optional, and it can start straight into the tray.
- **HTTPS**: the same port answers HTTPS and plain HTTP. LocalAPI makes its own local certificate (it only vouches for local and private names), or uses yours. "Trust on this PC" sets up Windows apps and browsers in one click.
- **Scoped API keys**: make a key per app or device, each opening only the endpoints you choose. Full keys are shown once; the admin key or a two-step code (any authenticator app) shows them again.
- **Admin key**: shown once when it's made; LocalAPI stores only its fingerprint.
- A refreshed look: a pastel mint accent next to the lilac, a new icon, and livelier feedback when you press buttons, copy keys or save.

## Install

- **Installer (recommended)**: download `LocalAPI-Setup-v0.2.0.exe` and run it.
- **Portable**: download `LocalAPI-v0.2.0-windows-x64.zip`, unzip it anywhere, and run `localapi.exe`.

The app isn't code-signed yet, so Windows SmartScreen may ask you to confirm ("More info" → "Run anyway"). `SHA256SUMS.txt` lists the checksums of both downloads.

Settings from v0.1.0 carry over: the old shared key becomes a key named "Main key", and endpoint keys keep working.

The agents themselves must already be installed and signed in. LocalAPI uses your existing subscriptions; it doesn't include any. Windows 10/11, 64-bit.

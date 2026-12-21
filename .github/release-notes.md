Lunta is a reference manager for scientific papers: your library, a reading view made from each paper, highlights and notes, citations in Word and Google Docs, and sync across your devices.

## Which file do I need?

| Your computer or phone | Download | How to install |
|---|---|---|
| **Mac** (Apple silicon: M1 or newer) | [`Lunta-VERSION-Mac-AppleSilicon.zip`](https://github.com/christoffermattssonlangseth/lunta/releases/download/vVERSION/Lunta-VERSION-Mac-AppleSilicon.zip) | Unzip and drag **Lunta** to Applications. Signed and notarized by Apple. |
| **Windows** | [`Lunta-VERSION-Windows-Setup.exe`](https://github.com/christoffermattssonlangseth/lunta/releases/download/vVERSION/Lunta-VERSION-Windows-Setup.exe) | Run the installer. ([`Lunta-VERSION-Windows.msi`](https://github.com/christoffermattssonlangseth/lunta/releases/download/vVERSION/Lunta-VERSION-Windows.msi) is the same app for managed installs.) |
| **Linux** (Ubuntu, Debian) | [`Lunta-VERSION-Linux-Ubuntu-Debian.deb`](https://github.com/christoffermattssonlangseth/lunta/releases/download/vVERSION/Lunta-VERSION-Linux-Ubuntu-Debian.deb) | `sudo apt install ./Lunta-VERSION-Linux-Ubuntu-Debian.deb` |
| **Linux** (any other) | [`Lunta-VERSION-Linux.AppImage`](https://github.com/christoffermattssonlangseth/lunta/releases/download/vVERSION/Lunta-VERSION-Linux.AppImage) | Make it executable (`chmod +x`) and run it. |
| **Android** | [`Lunta-VERSION-Android.apk`](https://github.com/christoffermattssonlangseth/lunta/releases/download/vVERSION/Lunta-VERSION-Android.apk) | Open it on the phone and allow installing from this source. Later versions install over it. |
| **Browser extension** (Chrome, Edge, Firefox; any computer with Lunta) | [`Lunta-VERSION-Chrome-Extension.zip`](https://github.com/christoffermattssonlangseth/lunta/releases/download/vVERSION/Lunta-VERSION-Chrome-Extension.zip) | Unzip it, open `chrome://extensions`, turn on **Developer mode**, click **Load unpacked** and choose the unzipped folder. ([More](https://github.com/christoffermattssonlangseth/lunta#browser-extension-and-add-ins)) |
| **AI agents on a Linux server** (no Lunta app there; for people who run Claude Code, Codex or another MCP client on a server) | [`lunta-mcp-VERSION-linux-x86_64.tar.gz`](https://github.com/christoffermattssonlangseth/lunta/releases/download/vVERSION/lunta-mcp-VERSION-linux-x86_64.tar.gz) ([ARM64](https://github.com/christoffermattssonlangseth/lunta/releases/download/vVERSION/lunta-mcp-VERSION-linux-arm64.tar.gz)) | Unpack it and follow its README: it works on a Lunta library in a folder synced to the server, such as OneDrive. ([Guide](https://github.com/christoffermattssonlangseth/lunta/blob/main/docs/agent-server.md)) |
| iPhone | — | Not on this page; it comes through TestFlight or the App Store. |

**Source code** (zip / tar.gz) is the project's code at this version; you don't need it to use Lunta.
`Lunta-VERSION-Google-Play.aab` is the same Android app packaged for the Google Play Store; phones can't install it directly, so take the `.apk`.

## Sharing one library

The Mac and iPhone keep the library in iCloud. Android, Windows and Linux use a "Lunta" folder in Google Drive: on the Mac, **Lunta › Google Drive for Android…** keeps the two in sync.

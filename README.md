# Beebeeb Pass

Beebeeb Pass is the password and secrets manager: logins, notes, cards, SSH keys and server secrets, shared with the people who need them, and released to a CLI or an agent only after you approve it on your phone. It is end-to-end encrypted: keys stay on your devices, and Beebeeb can't read what you store. Made in Europe by Initlabs B.V.

This repository holds **every Pass client in one place** for now, so the clients are designed and built to match each other. The server side extends the existing Beebeeb server, and shared logic and crypto extend Beebeeb core; neither lives here.

**Status:** design stage. No client code yet. Design boards cover every screen and state on every platform, plus a feature-parity matrix.

## Layout

| Directory | Platform | What it does |
|---|---|---|
| `mobile/` | iOS and Android | the vault, AutoFill, push approval of agent requests |
| `desktop/` | macOS and Windows | the vault and approvals at the desk |
| `web/` | pass.beebeeb.io | the web vault: import, sharing, agent access log |
| `extension/` | Chrome and other Chromium browsers | fill, save and generate on every site |

The directories appear as each client starts. The stack for each client is decided in its spec before any code (contract first), and reuses what the Drive clients already ship wherever it fits.

```mermaid
flowchart LR
    mobile["mobile/ · iOS and Android"]
    desktop["desktop/ · macOS and Windows"]
    web["web/ · pass.beebeeb.io"]
    extension["extension/ · Chrome and other Chromium browsers"]
    core["beebeeb-io/core<br/>crypto, sync, shared logic"]
    server["beebeeb-io/server<br/>API"]
    mobile --> core
    desktop --> core
    web --> core
    extension --> core
    core --> server
```

## Rules that apply here
- Encryption happens on the device, through Beebeeb core. No client implements its own crypto.
- No US systems in the data path.
- Product copy says "Europe" or "the EU", and never names a hosting provider. A location that isn't live is never shown as live.
- Every feature exists on every platform where it can, and matches across them. The design boards' parity matrix is the checklist.

This repository is private.

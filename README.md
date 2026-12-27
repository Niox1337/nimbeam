# Nimbeam

Less weight. More flow.

A native workspace for AI coding agents, built with Rust and CPUI. Many agents, one conductor.

Nimbeam runs installed coding agents including Claude Code, Codex, Antigravity, OpenCode, Gemini, Copilot, Grok, DeepSeek, WorkBuddy, Kimi, Qwen, Qoder, TRAE, MiniMax and Pi. Turn on the ones you use in the settings, which the plus below the prompt opens. Claude Code and Codex can have several accounts. The settings also show where you are signed in and start the sign-in in a terminal.

Use Settings or edit [config.json](docs/config.md) to customise Nimbeam.

## Privacy

Nimbeam collects nothing. It has no telemetry, no account and no server. Its only network request checks your DeepSeek balance using the API key saved in Settings or, if none is saved, `DEEPSEEK_API_KEY` from your environment or login shell. Keys you save in Nimbeam go to Keychain on macOS, Credential Manager on Windows or Secret Service on Linux.

Conversations are stored as plain files on your computer. On a Mac they are in `~/Library/Application Support/Nimbeam`.

The agents are separate programs. They connect to their makers under your own accounts and follow their own privacy settings.

# Nimbeam

Less weight. More flow.

A native workspace for AI coding agents, built with Rust and CPUI. Many agents, one conductor.

Nimbeam runs installed coding agents including Claude Code, Codex, Antigravity, OpenCode, Gemini, Copilot, Grok, DeepSeek, WorkBuddy, Kimi, Qwen, Qoder, TRAE, MiniMax and Pi. Turn on the ones you use in the settings, which the plus below the prompt opens. Claude Code and Codex can have several accounts. The settings also show where you are signed in and start the sign-in in a terminal.

## What it does

- **Projects** give a folder its own name, instructions, commands and default agent.
- **Instructions** reach every agent. Nimbeam never changes your `CLAUDE.md` or `AGENTS.md`.
- **Saved prompts** are typed with `/name`.
- **Fork** copies a conversation into a new thread. **Rewind** goes back to before a prompt, for the conversation, the files or both. The full conversation stays in the archive.
- **Import conversation** continues Claude Code and Codex sessions that began in a terminal. The original files are only read.
- **Pull requests** can be created and followed from Changes, with their checks. This needs the GitHub CLI.
- **Folders over SSH** open with the server button beside the folder button. The agent, Changes, the editor and the terminal then work on that host, which needs the agent installed and signed in. An agent stops when the connection is lost. macOS, Linux and Windows hosts work.
- **Proxy** in the settings applies to agents, sign-in and Git, whether it is an HTTP or a SOCKS proxy. Hosts over SSH use it through the connection, unless they have a proxy of their own.
- **MCP servers** are set up once for every agent except Pi. Read only threads do not use them.

Use Settings or edit [config.json](docs/config.md) to customise Nimbeam.

## Privacy

Nimbeam collects nothing. It has no telemetry, no account and no server. It makes two kinds of network requests by itself. Usage checks your DeepSeek balance at `api.deepseek.com` using the API key saved in Settings or, if none is saved, `DEEPSEEK_API_KEY` from your environment or login shell. Comparing models in a workflow reads public rankings from Hugging Face when the saved ones are older than a day.

Phones and other computers can connect only after you add one. This computer then listens on your local network for the devices you paired. See [Phones and other computers](docs/phones.md).

Keys you save in Nimbeam go to Keychain on macOS, Credential Manager on Windows or Secret Service on Linux.

Conversations are stored as plain files on your computer. On a Mac they are in `~/Library/Application Support/Nimbeam`.

If the GitHub CLI is installed and signed in, Changes asks it for the pull request of your branch. Nimbeam never sees its token.

When you open a folder over SSH, Nimbeam copies a small helper program to `~/.nimbeam` on that host and uses your own `ssh` and its configuration. Files you attach are copied to the host. Passwords and passphrases go straight to `ssh` and are not stored.

MCP servers you add are started or contacted by the agents. Nimbeam stores the names of their environment variables and never the values.

The agents are separate programs. They connect to their makers under your own accounts and follow their own privacy settings.

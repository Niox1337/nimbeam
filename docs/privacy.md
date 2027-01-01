# Privacy

Nimbeam has no telemetry and no account. Conversations are plain files on your computer. On a Mac they are in `~/Library/Application Support/Nimbeam`.

Nimbeam keeps a log for finding problems in the same folder, `nimbeam.log`. It names your programs, folders and the errors of agents, but no keys it recognises. It stays on your computer. Look through it before you share it.

## Requests by Nimbeam

- **Usage** checks your DeepSeek balance at `api.deepseek.com` with the key saved in Settings or, if none is saved, with `DEEPSEEK_API_KEY` from your environment or login shell. While the DeepSeek agent is not in use, only the saved key is used.
- **Usage** also reads the limits of OpenCode Go at `opencode.ai` if you save a key for it under OpenCode in Settings. The key is used for nothing else.
- **Model scores** for workflows and Orchestra are public rankings from Hugging Face. They are read again when the saved ones are older than a day.
- **Computer use** downloads its driver from GitHub when you turn it on.
- **Updates** asks GitHub for the newest release once an hour. Turn it off in Settings → About. A new version is only downloaded when you click it.
- **Changes** asks the GitHub CLI for the pull request of your branch if it is installed and signed in. Nimbeam never sees its token.

## Agents

The agents are separate programs. They connect to their makers under your own accounts and follow their own privacy settings. MCP servers you add are started or contacted by the agents. Nimbeam stores the names of their environment variables and never the values.

Nimbeam never changes your `CLAUDE.md` or `AGENTS.md`. Imported conversations are only read.

## Keys

Keys you save go to Keychain on macOS, Credential Manager on Windows or Secret Service on Linux.

## Phones and other computers

They can connect only after you add one. This computer then listens on your local network for the devices you paired. The relay is off by default. It passes on encrypted packets and cannot read them. See [Phones and other computers](phones.md).

## Hosts over SSH

Nimbeam copies a small helper program to `~/.nimbeam` on the host and uses your own `ssh` and its configuration. Files you attach are copied to the host. Passwords and passphrases go straight to `ssh` and are not stored.

Agents, their services, terminals and Git run on the host. They use the network and the proxy of the host, unless you choose the network of this computer for a host in Settings → Network. They then go online through this computer and its proxy, but not to this computer or your local network. Otherwise the only way back is for the tools of Nimbeam, over the SSH connection. They ask you before they change settings or act on other threads. The language is the one setting they change without asking.

Agents there are not told about this computer. They see the threads, projects and settings that concern their host, without paths, proxies or devices of this computer. They and their services do not get the address you connect from or your forwarded SSH keys.

When you open a `localhost` link in a thread on a host, Nimbeam opens that port on this computer, only for programs here, until the connection ends.

An agent goes on when the connection is lost, and Nimbeam picks it up again. It ends after a day without a connection, or at once if you choose that in Settings → Network. On Linux hosts that end all programs at the logout, Nimbeam turns on lingering for your account.

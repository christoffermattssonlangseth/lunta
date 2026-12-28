# Lunta's agent server on a Linux server

Lunta for Mac, Windows and Linux includes an MCP server, `lunta-mcp`, that lets AI agents (Claude Code,
Codex, Cursor, Claude Desktop, any MCP client) search, read, cite and add to your Lunta library. The apps
connect it for you (**Connect AI Agents…**).

This download is the same server on its own, for a computer where the Lunta app isn't installed: a
Linux server, a research platform or a shared compute machine that runs agents for you. It works on a
**library folder** that the server can read and write, for example a OneDrive, SharePoint, Dropbox or
network-drive folder that is synced both to your own computer and to the server.

## What you need

- A Lunta library kept in a folder you chose:
  - **Mac:** Lunta › **Library Storage…** › **Move to a Folder You Choose…**
  - **Windows, Linux:** Settings ▾ › **Library Storage…** › **Move to Another Folder…**
  - (An iCloud library, or one in Lunta's own Google Drive sync, can't be reached from a server: the
    files aren't in an ordinary folder there.)
- The same folder on the server, kept in sync with your computer (OneDrive's or Dropbox's sync, `rclone
  bisync`, a mounted network share).
- Linux on x86-64 or ARM64 with glibc 2.28 or newer: RHEL, Rocky or Alma 8, Debian 10, Ubuntu 20.04 or later.

## Install

```sh
tar xzf lunta-mcp-VERSION-linux-x86_64.tar.gz        # or …-linux-arm64
cd lunta-mcp-VERSION-linux-x86_64
./lunta-mcp --help
```

Keep `libpdfium.so` next to `lunta-mcp`: the server reads PDFs with it (the PDF's own text, PDF
conversion). Optionally link the command-line tool into your path: `ln -s "$PWD/lunta-mcp" ~/.local/bin/lunta`.

## Point it at the library

Set `LUNTA_LIBRARY` to the library folder: the one with `papers/` and `ops/` in it.

```sh
export LUNTA_LIBRARY="$HOME/OneDrive/Lunta"
lunta-mcp search spatial transcriptomics      # check that it finds your papers
```

## Connect an agent

**Claude Code:**

```sh
claude mcp add lunta --scope user --env LUNTA_LIBRARY="$HOME/OneDrive/Lunta" -- /path/to/lunta-mcp
```

**Codex** (`~/.codex/config.toml`):

```toml
[mcp_servers.lunta]
command = "/path/to/lunta-mcp"
env = { LUNTA_LIBRARY = "/home/you/OneDrive/Lunta" }
```

**Any other MCP client** (stdio):

```json
{ "mcpServers": { "lunta": { "command": "/path/to/lunta-mcp", "env": { "LUNTA_LIBRARY": "/home/you/OneDrive/Lunta" } } } }
```

## Folders the agent may have files read from

`check_manuscript_citations` can read a manuscript from a file (`path`), and a `.tex` file's
`\bibliography` files beside it. Lunta reads such files only inside folders you approve, and never
from the library folder, even inside an approved one. Paths are resolved (`..` and symbolic links)
before they are compared. With no folder approved, the agent passes the manuscript's text instead.

```sh
lunta-mcp folders add ~/papers/grant-2027     # approve a folder
lunta-mcp folders remove ~/papers/grant-2027
lunta-mcp folders                             # list them
```

The list is kept in `~/.config/Lunta/agent-folders.json` (or `$XDG_CONFIG_HOME/Lunta`). You can
also set `LUNTA_AGENT_FOLDERS` (folders separated by `:`) in the client's `env`, beside
`LUNTA_LIBRARY`. On a Mac, Windows or Linux computer with the app, use Connect AI Agents… ›
Manuscript Folders.

This limits what Lunta reads for an agent. It is not a sandbox: an agent that has its own shell or
file tools can read files with those, without Lunta.

## How the agent's changes reach your devices

The agent writes as a device of its own: its changes (papers added, tags, notes, highlights) go into
`ops/agent-….jsonl` in the library folder, beside your computers' change logs. The folder's sync takes
that file to your computer, and Lunta picks the changes up there, while the app is open or the next time
it starts. Nothing is ever written over another device's log, so the agent can work while you do.

The agent keeps its own search index and its device id in `~/.cache/Lunta/agent` (or
`$XDG_CACHE_HOME/Lunta/agent`) on the server. Give each person their own Linux account or `HOME`, and
their own library folder.

## Command-line use

The same binary answers on the command line:

```sh
lunta-mcp search csf lactate
lunta-mcp read <id> "how many patients"
lunta-mcp cite <id> <id> --style vancouver
lunta-mcp path <id> pdf
```

## Licences

Lunta is MIT-licensed (`LICENSE`). PDFium is BSD-3-Clause (`PDFIUM-LICENSE` and `pdfium-licenses/`),
from [bblanchon/pdfium-binaries](https://github.com/bblanchon/pdfium-binaries).

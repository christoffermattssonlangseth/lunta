import Foundation

/// The folder **Set Up with Styrman…** makes (StyrmanSetup.swift): a git repository where Claude Code or Codex,
/// started from the phone through Styrman, works on the Lunta library through `lunta-mcp` and nothing else, with
/// Styrman forms (`.styrman/forms/<slug>.toml`) for the common jobs.
///
/// Styrman runs a form only after the owner has accepted that exact file (`styr forms accept` in a terminal), and any
/// change to it, even to a comment, needs accepting again. So the forms are written on first setup and on **Update
/// Forms** only, when `formsVersion` is newer than the `# lunta-forms vN` line at the top of the files on disk.
/// Bump `formsVersion` (and that first line in every form) whenever a form changes.
///
/// The strings are raw (`#"""…"""#`) and start and end at the first column: apple/styrman-tests reads them out of this
/// file, parses each form as TOML and checks it against Styrman's form schema (`node --test apple/styrman-tests/`).
enum StyrmanTemplate {
    static let formsVersion = 1

    struct Form {
        let slug: String
        let toml: String
        var path: String { ".styrman/forms/\(slug).toml" }
    }

    /// The version in a form file's first line (`# lunta-forms v3` → 3); nil when it isn't one of Lunta's.
    static func version(ofForm text: String) -> Int? {
        guard let first = text.split(separator: "\n", maxSplits: 1, omittingEmptySubsequences: false).first else { return nil }
        let line = first.trimmingCharacters(in: .whitespaces)
        let prefix = "# lunta-forms v"
        guard line.hasPrefix(prefix) else { return nil }
        return Int(line.dropFirst(prefix.count).prefix(while: \.isNumber))
    }

    // MARK: agent settings

    /// `.mcp.json`: the same server entry Connect AI Agents… writes (the bundled lunta-mcp, no arguments).
    static func mcpJSON(server: String, merging old: Data? = nil) -> Data? {
        var j: [String: Any] = [:]
        if let old {
            guard let parsed = try? JSONSerialization.jsonObject(with: old) as? [String: Any] else { return nil }
            j = parsed
        }
        var servers = j["mcpServers"] as? [String: Any] ?? [:]
        servers["lunta"] = ["command": server]
        j["mcpServers"] = servers
        return try? JSONSerialization.data(withJSONObject: j, options: [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes])
    }

    /// `.claude/settings.json`. Lunta's tools are allowed without asking; the tools that run commands or change files
    /// are removed (a deny rule wins over any allow, in every settings file). WebSearch stays for finding papers;
    /// WebFetch is denied because a fetched address can carry what the agent has read out of the library.
    /// `enabledMcpjsonServers` approves the .mcp.json server once the folder is trusted.
    static let claudeSettings = #"""
{
  "enabledMcpjsonServers": ["lunta"],
  "permissions": {
    "allow": ["mcp__lunta__*", "WebSearch", "Edit(/drafts/**)"],
    "deny": ["Bash", "NotebookEdit", "WebFetch"]
  }
}
"""#

    /// `.codex/config.toml`, which Codex reads once the folder is trusted: Lunta's server, a read-only sandbox and no
    /// shell tool. Top-level keys come before the tables.
    static func codexConfig(server: String) -> String {
        let head = #"""
# Written by Lunta (Set Up with Styrman…). Codex reads this file once you trust this folder.
# Codex started here works on your Lunta library through Lunta's tools: it can't run commands or change files.
sandbox_mode = "read-only"
approval_policy = "on-request"

[features]
shell_tool = false

"""#
        // through codexConfig, so writing it again later gives the same file
        return AgentConnectView.codexConfig(head, server: server)
    }

    static let gitignore = #"""
.claude/settings.local.json
drafts/
"""#

    /// CLAUDE.md and AGENTS.md (the same text: Claude Code reads the first, Codex the second).
    static let agentGuide = #"""
# Lunta agent folder

This folder was made by Lunta (Set Up with Styrman…). Sessions started here, usually from the owner's phone
through Styrman, work on the owner's Lunta library: their scientific papers, highlights, notes and collections.

## How to work

- Use only the `lunta` tools. Don't create, edit or run files here, except a long result (a review draft, a long
  summary) written as Markdown into `drafts/`, with its full path in your reply.
- Find papers with `search_papers` and `list_papers`, then work from their ids. `library_overview` lists the tags and
  collections; `find_new_papers` searches the published literature beyond the library.
- Read the paper (`read_paper`, with `query` for the passages you need) rather than answering from memory, and quote
  it word for word when you say what it shows. Before reporting a typo, a garbled passage or a broken reference,
  check the PDF's own text (`read_paper` with `source: "pdf"`): the reading view is converted and can be wrong.
- Cite with Lunta links. A paper: the `open_in_app` link the tools return, `lunta://open?id=<paper id>`. A highlight
  or note: `lunta://open?id=<paper id>&highlight=<highlight_id>`. Write citations as Markdown links, e.g.
  `[Smith et al. 2021](lunta://open?id=…)`; use `cite` for a formatted reference list.
- Put the results into the library, where the owner reads them on the Mac and iPhone: papers with `add_paper`,
  collections with `add_to_collection`, tags with `tag_papers`, notes on a paper with `add_note` (pass `quote` with
  the passage a note is about), a whole-paper summary with `write_summary` (pass `keep_existing: true` if the paper
  already has one), highlights with `add_highlight`.
- End with a short summary of what you did: what you added or changed, where it is (collection, tag, which papers'
  notes), with links, and anything you couldn't do.

## Never

- Never delete or remove anything without asking first and getting a yes: no `update_highlight` with `delete`, no
  `remove: true` on `tag_papers` or `add_to_collection`, no replacing a summary the owner has (`write_summary`
  without `keep_existing`), no overwriting a paper's details with `update_paper` unless asked to correct them.
- Never name or describe a manuscript the owner is reviewing in confidence (a paper under peer review, not yet
  published) anywhere outside the owner's own library: not in searches of outside services (`find_new_papers`,
  `resolve_citations`), not in your summary if it might be shared. If unsure whether a paper is one, ask.
- Never invent papers, quotes, numbers or references. If a tool finds nothing, say so.
"""#

    // MARK: forms

    static let forms: [Form] = [
        Form(slug: "reading-list", toml: #"""
# lunta-forms v1 (written by Lunta; Update Forms in Lunta replaces this file, then accept it again)
title = "Reading list"
description = "Find the papers to read on a topic and add them to your library."
agent = "claude"
size = "medium"
worktree = false
allow_edit = true
instructions = """
Make a reading list of {{count}} papers on this topic: {{topic}}.

1. Search the library first (search_papers, a few different phrasings) to see what the owner already has on it.
2. Search the published literature with find_new_papers, several queries covering the topic's main angles. Prefer
   reviews and well-cited key papers first, then recent important work. Skip results marked as already in the library
   unless they belong on the list anyway.
3. Choose {{count}} papers in all (papers already in the library count too), in the order they should be read.
4. Add the new ones with add_paper (by DOI, with fetch_pdf true).
5. Put all of them in a collection with add_to_collection. The collection's name: {{collection}}. If that is empty,
   name it "Reading list: " followed by the topic in a few words.
6. On each paper, add_note one or two sentences: why it is on the list and what to read it for.
7. Reply with the list in reading order: each paper as a lunta:// link with authors and year, and one line on why.
"""

[[fields]]
name = "topic"
label = "Topic"
kind = "text"

[[fields]]
name = "count"
label = "How many papers"
kind = "number"
required = false
default = 15
min = 3
max = 50

[[fields]]
name = "collection"
label = "Put them in collection"
kind = "text"
required = false
"""#),

        Form(slug: "check-references", toml: #"""
# lunta-forms v1 (written by Lunta; Update Forms in Lunta replaces this file, then accept it again)
title = "Check references"
description = "Check a paper's reference list against the published record."
agent = "claude"
size = "medium"
worktree = false
allow_edit = true
instructions = """
Check the reference list of this paper: {{paper}} (a title, a DOI or a lunta:// link).

1. Find it in the library. A lunta:// link: the id is after "id=". A DOI or title: search_papers. If it isn't in the
   library, stop and say so (don't add it).
2. Get its reference list: read_paper with query "References" and then page on with offset until the list ends. If
   the reading view's list looks garbled, read it from the PDF (source "pdf", the last pages).
3. Pass the whole list to check_references (text, with markdown true).
4. Check the paper itself with library_status (id) for a retraction or correction.
5. add_note on the paper: "Reference check" and the date, how many references were verified, with minor
   differences, not found, pointing to a different work, retracted or corrected; then each problem reference with
   its number and what is wrong. Report "not found" as "could not be found in Crossref, OpenAlex or PubMed", not as
   invented.
6. Reply with the same summary and a lunta:// link to the paper.
"""

[[fields]]
name = "paper"
label = "Paper (title, DOI or Lunta link)"
kind = "text"
"""#),

        Form(slug: "journal-club", toml: #"""
# lunta-forms v1 (written by Lunta; Update Forms in Lunta replaces this file, then accept it again)
title = "Journal club"
description = "Prepare a paper for journal club: summary, key figures, questions, limitations."
agent = "claude"
size = "large"
worktree = false
allow_edit = true
instructions = """
Prepare this paper for a journal club: {{paper}} (a title, a DOI or a lunta:// link).

1. Find it in the library (a lunta:// link: the id is after "id="; otherwise search_papers). If it isn't there and a
   DOI was given, add it with add_paper; otherwise stop and say so.
2. Read the whole paper with read_paper, paging with offset until the end, including the figure captions and methods.
3. write_summary: what the paper asked, how, what it found and what the findings do and don't support, keeping every
   number as the paper states it. Set focus to "Journal club" and keep_existing to true.
4. Key figures: one add_note per key figure (the 3 to 5 that carry the argument), with quote set to the start of its
   caption word for word; the note says what the figure shows and what to look at in it.
5. add_note "Journal club: discussion questions": 5 questions that get a group talking (about the design, the
   controls, alternative explanations, what would change their mind, what comes next), each tied to a passage.
6. add_note "Journal club: limitations": the limitations the authors state and those they don't, each with the
   passage it concerns quoted.
7. Reply with a short overview and a lunta:// link to the paper; the notes and summary are in Lunta.
"""

[[fields]]
name = "paper"
label = "Paper (title, DOI or Lunta link)"
kind = "text"
"""#),

        Form(slug: "find-missing", toml: #"""
# lunta-forms v1 (written by Lunta; Update Forms in Lunta replaces this file, then accept it again)
title = "Find missing papers"
description = "Find important papers a collection is missing."
agent = "claude"
size = "medium"
worktree = false
allow_edit = true
instructions = """
Find up to {{how_many}} important papers that are missing from the collection {{collection}}.

1. list_papers with that collection, paging with offset until you have all of them. If no collection has that name,
   check library_overview for the closest one; if none fits, stop and say so.
2. Work out what the collection is about from the titles and abstracts (get_paper for a few if needed).
3. Search with find_new_papers, several queries for its main themes and for the key papers the collection's papers
   build on. Keep results that aren't in the library and that the collection clearly should have: foundational
   papers, major reviews, important recent work.
4. Add at most {{how_many}} of them with add_paper (by DOI, fetch_pdf true), and put them in a collection named
   after the original with " - suggestions" added (add_to_collection). Don't change the original collection.
5. On each, add_note one or two sentences: why the collection needs it, naming the collection's papers it relates to.
6. Reply with the list: each paper as a lunta:// link with authors and year, and why.
"""

[[fields]]
name = "collection"
label = "Collection"
kind = "text"

[[fields]]
name = "how_many"
label = "How many papers"
kind = "number"
required = false
default = 10
min = 1
max = 50
"""#),

        Form(slug: "highlights-summary", toml: #"""
# lunta-forms v1 (written by Lunta; Update Forms in Lunta replaces this file, then accept it again)
title = "Summarise my highlights"
description = "What you highlighted and noted, grouped into themes."
agent = "claude"
size = "medium"
worktree = false
allow_edit = true
instructions = """
Summarise the owner's highlights and notes. Scope: {{scope}}. Collection (when the scope is a collection): {{collection}}.

1. Last 7 days: list_highlights (newest first, limit 200), paging with offset while the highlights' created dates are
   within the last 7 days; keep those. A collection: list_highlights with that collection, all pages; if no
   collection has that name, check library_overview for the closest one, or stop and say so.
2. Group them into themes across papers. Under each theme, give the points: the highlight word for word in quotes,
   or the owner's note marked as theirs, each cited with its paper (authors, year) as
   [Author Year](lunta://open?id=<paper_id>&highlight=<highlight_id>). Never present your own words as a highlight.
3. After the themes: two or three lines on what stands out (open questions, contradictions, papers to go back to).
4. Lunta has no note for a set of papers, so the summary is your reply: don't add notes or change anything in
   Lunta. When it is longer than a screen, also write it to drafts/highlights-<date>.md in this folder (the only
   place you may write files) and give that file's full path in your reply.
"""

[[fields]]
name = "scope"
label = "Which highlights"
kind = "choice"
choices = ["Last 7 days", "A collection"]

[[fields]]
name = "collection"
label = "Collection (for A collection)"
kind = "text"
required = false
"""#),

        Form(slug: "review-draft", toml: #"""
# lunta-forms v1 (written by Lunta; Update Forms in Lunta replaces this file, then accept it again)
title = "Review draft"
description = "Draft a literature review from a collection, cited with Lunta links."
agent = "claude"
size = "large"
worktree = false
allow_edit = true
instructions = """
Write a draft literature review of the papers in the collection {{collection}}. Length: {{length}}
(1 page is about 500 words, 3 pages about 1500, a full review as long as the papers need).

1. list_papers with that collection, all pages. If no collection has that name, check library_overview for the
   closest one, or stop and say so.
2. Read the papers (read_paper, with query for the parts you need; whole papers for the central ones) and the owner's
   highlights in them (outline_from_highlights with the collection). Base every claim on what the papers say.
3. Write the review in Markdown: a title, an introduction, sections by theme (not one paper after another), where
   the papers agree and disagree, the gaps, and a short conclusion. Cite each claim author-year as a link,
   [Smith et al. 2021](lunta://open?id=<paper id>), and keep numbers as the papers state them.
4. End with a References list from cite (the papers you cited, style apa).
5. Lunta has no note for a collection, so write the draft to drafts/review-<collection>-<date>.md in this folder
   (the only place you may write files; lower case, hyphens for spaces) and give that file's full path in your
   reply with a short outline of it. Don't add notes or change anything in Lunta.
"""

[[fields]]
name = "collection"
label = "Collection"
kind = "text"

[[fields]]
name = "length"
label = "Length"
kind = "choice"
choices = ["1 page", "3 pages", "Full review"]
"""#),
    ]
}

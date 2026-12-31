<p align="center">
  <img src="design/logo-1024.png" width="140" alt="Lunta logo">
</p>

<h1 align="center">Lunta</h1>

<p align="center"><strong>Reader and reference manager for scientific papers.</strong><br>
Mac · iPhone · iPad · Android · Windows · Linux</p>

<p align="center"><em>Lunta</em> is Swedish for a thick bundle of papers.</p>

---

Lunta turns every paper into a clean reading view that fits your screen, keeps your highlights and notes in
sync across your devices, and helps you find what to read next. Your library stays in your own iCloud or
Google Drive: no account, no server, nothing collected.

## Download

**[Latest release](https://github.com/christoffermattssonlangseth/lunta/releases/latest)** for Mac, Windows,
Linux and Android (the release page says which file you need), plus the browser extension. iPhone and iPad:
**[Lunta on the App Store](https://apps.apple.com/app/lunta/id6835403752)**.

Lunta for Mac needs macOS 15 Sequoia or newer on Apple silicon (M1 or newer); Lunta for iPhone and iPad
needs iOS 18 or iPadOS 18 or newer. The assistant (Ask), the Summary card, the summaries and screening in
New for You and suggested topics need macOS 26 or iOS 26 or newer (Apple Intelligence, or the open model
from macOS 27 or iOS 27); everything else works the same on the older systems.

Lunta updates itself on Mac, Windows, Linux (AppImage) and Android: once a day it asks GitHub whether
there is a newer version and offers to install it (**Check for Updates** is in the Lunta menu on the Mac,
under Settings elsewhere, where the daily check can be turned off). The Linux .deb is updated by
downloading the new one; Lunta says when there is one. Lunta 1.0.5 and earlier don't update themselves:
download the newest version once more by hand.

**New to Lunta?** Start with **[Getting started](https://getlunta.app/getting-started.html)**:
which setup fits your devices, and how to move your library from Zotero, Mendeley, ReadCube or EndNote
([step-by-step import guide](docs/importing.md)).

## What it does

- **Read:** each paper becomes a reflowable reading view, with tappable figures and citations, real
  equations, themes, and scroll or page turning. The PDF is one tap away. Click a citation, in the reading
  view or the PDF, to see the reference and add it to your library.
- **Highlight and note:** four colours, a highlight mode for marking quickly, Apple Pencil on iPad. Highlights
  sync everywhere and are searchable. With pages turned on an iPhone or iPad, a highlight can run on past the
  page's end: drag the selection to the edge (or choose **Highlight to…**), turn, and tap where it should end.
- **Explain** (Mac, iPhone, iPad, Windows, Linux and Android) — Select a passage or equation in the reading view
  and choose **Explain**. Click the ✦ to read the answer again on any device. On Windows, Linux and Android,
  choose Claude, ChatGPT or a compatible service (or, on Android, the on-device model) in **Settings › Explanations** and enter your own API
  key. Lunta asks before sending the passage, nearby text, title, abstract and optional **About me** to
  that service. It remembers your choice for each paper. **Keep Away from AI** turns Explain off for a paper.
- **Books and theses:** a whole book PDF becomes a reading view too. Lunta tells a book from a paper (its
  length, the PDF's own table of contents, an ISBN, contents and index pages) and then takes the chapters from
  the book's table of contents and leaves out running heads and the printed contents. Big reading views open
  one chapter at a time, with the contents, search, highlights and Listen working across the whole book.
- **Library:** add papers by DOI, PubMed ID, arXiv link or PDF, or straight from your browser with the
  [Lunta extension](#browser-extension-and-add-ins) (Chrome, Edge, Firefox, Safari). Lunta finds legal
  open-access PDFs (also from PubMed pages), and never swaps a published paper for its preprint. Folders, tags, Smart Folders,
  stars and a Must Read list, with full-text search.
- **Open in Lunta (Windows and Linux)** — Choose **Open with › Lunta** for a PDF, BibTeX (`.bib`) or RIS
  (`.ris`) file, or [drop several files on the library](docs/importing.md). To link to a paper from your
  notes, right-click the paper and choose **Copy Link**. The `lunta://open` link opens it in the reader
  on a computer with the same library. Links from summaries can take you straight to a highlight.
- **Web pages and blog posts:** paste any link (a blog post, documentation, a news story) and Lunta saves
  it as a web page you can cite: its title, authors, date and site read from the page, the address and the
  day you read it, and a clean reading view of the text (code blocks, quotes, images and tables kept;
  menus, comments and share buttons left out). A page that turns out to have a DOI is added as that paper.
- **Citation Map** — Follow a paper’s references and see which papers cite it. Select a paper to read its
  abstract before adding it to your library. Switch from **Network** to **Timeline** to see how the work
  developed over the years. Lunta remembers your view on each device.
- **New for You:** every morning, new papers picked for your research, with a short summary. Add your ORCID
  iD and it also learns from your own papers and shows new papers citing them.
- **Listen and ask:** papers read aloud in a natural voice (Kokoro, on every platform: the paragraph being read
  follows along, and it keeps playing from the lock screen), a paper in another language (Swedish, say) in the
  system's voice for that language, and an assistant that answers questions about a
  paper or your library, both running on your device.
- **Cite:** 12 citation styles and ~10,000 journal styles, BibTeX and RIS, citing in Word and Google Docs, and for LaTeX fixed
  citation keys and a .bib file that keeps itself up to date.
- **Keep it tidy:** **Clean Up Library** proposes what to fix (duplicates and preprints with their published
  version, missing DOIs, PDFs and reading views, tags for untagged papers, new tags or folders by topic) and
  changes nothing until you tick it; **Check for Retractions and Published Versions** and **Check This Paper's
  References** compare your papers with the published record. **Outline from Highlights…** turns a folder's
  highlights into a Markdown outline, every point your own quote with its citation; its **Summary** has the
  on-device model condense them into a few sentences, each citing the highlights it comes from (sentences that
  cite nothing or say more than their highlights are left out; tap a citation for the quote).
- **Agents:** an [MCP server](docs/development.md#ai-agents-mcp) so Claude and other AI agents can search,
  read, cite and highlight in your library.

## Browser extension and add-ins

### Browser extension: Chrome, Edge, Firefox (Mac, Windows, Linux)

Saves the paper you're looking at to Lunta, with its PDF, using the access your browser already has (your
institution's subscription, for example). On a journal's article page, **Use this page's full text** turns
the page you're reading into the paper's reading view. On PubMed, **Find PDF** gets a free, legal copy.
On any other page (a blog post, documentation), click the toolbar button and **Save as web page**.
It works in Chrome, Edge, Brave and other Chromium browsers, and in Firefox.

In the Lunta panel, choose a folder, type tags (press Enter or comma after each one) and add a note.
Each browser remembers its last folder. Choose **Library** to save without adding a folder. If the
paper is already in Lunta, you can still add a folder, tags or a new note. Earlier notes stay in place.

On PubMed or Google Scholar results, or a page with at least three different DOI links, choose
**Save N papers…**. On an article page, look for this button in the Lunta panel. Check the list,
choose a folder and tags for the whole selection, then click **Save to Lunta**. Papers marked
**In Lunta** start unticked. You can also tick results on the page before opening the list.

**Firefox:** install it from [Firefox Add-ons](https://addons.mozilla.org/firefox/addon/lunta/) (one click; updates come by themselves).

**Chrome Web Store:** submitted, in review. Once it's approved, installing is one click and the link will be
here. Until then, install it in Chrome, Edge or Brave from the release:

1. Download **`Lunta-…-Chrome-Extension.zip`** from the
   [latest release](https://github.com/christoffermattssonlangseth/lunta/releases/latest) and unzip it.
   Keep the folder somewhere permanent (Chrome loads the extension from it).
2. Open **`chrome://extensions`** (Edge: `edge://extensions`) and turn on **Developer mode** (top right).
3. Click **Load unpacked** and choose the unzipped folder.
4. Pin it: click the puzzle piece in the toolbar, then the pin next to **Lunta**.

Lunta must be open on the same computer: the extension talks only to the app, never to a server. To update,
unzip the new version over the old folder and click ↻ on the extension in `chrome://extensions`.

### Safari (Mac, iPhone, iPad)

The extension comes with the Lunta app, so there's nothing to download:

- **Mac:** open Lunta once, then in Safari choose **Safari › Settings › Extensions**, tick **Lunta** and
  allow it on all websites. It works like the Chrome extension (Lunta must be open).
- **iPhone and iPad:** in the **Settings** app, **Apps › Safari › Extensions › Lunta**: turn it on and
  allow it on all websites. On an article page, open Safari's extensions menu (the puzzle piece, or **aA**)
  and choose **Lunta**. What you save goes straight to Lunta on the same device; open Lunta to finish
  (the panel has an **Open Lunta** link). The folder and tag suggestions reflect the last time
  you opened Lunta. Single papers and selections go through the same inbox.

**Android:** there are no extensions in Chrome for Android. Instead, open a paper's **Journal page** in Lunta,
sign in there if needed, and tap **Use this page's full text**.

### Word and Google Docs

Cite from your library while you write: citations in 12 styles or any of ~10,000 journal styles, several papers
in one citation, a reference list that updates itself, and renumbering after edits. **Click a citation** to see
its papers, remove one or add more, and give a paper a page or another locator ("p. 12", "fig. 3"), a prefix
("see"), a suffix, or leave the author out ("(2024)") or put it in the text ("Kukanja et al. (2024)"), with
**Page…** next to it. Documents keep a copy of the papers they cite, so co-authors without your
library (and you, with Lunta closed) can still update them.

- **Word (Mac):** in Lunta, **Lunta › Citations in Word & Google Docs…** › **Trust Certificate** (your Mac asks
  for your password once) › **Install in Word**. Restart Word and open **Home › Add-ins › Lunta Citations** once;
  from then on **Cite** is on the Home tab. Lunta for Mac must be open while you cite.
- **Word (Windows):** in Lunta, **Settings ▾ › Citations in Word & Google Docs…** › **Trust Certificate…** (Windows
  asks "Do you want to install this certificate?" for *Lunta Local CA*: **Yes**; no administrator needed) ›
  **Install in Word**. Quit Word and open it again: **Cite** is on the Home tab. Lunta must be open while you cite.
- **Word on the web (Windows, Linux, Mac):** trust the certificate as above (on Linux, Lunta adds it to Chrome and
  Firefox if `certutil` is installed, `libnss3-tools`; otherwise the window says how to import it), then **Save
  Manifest…** in the same window and, in Word on the web, **Home › Add-ins › More Settings › Upload My Add-in**.
- **Google Docs (Chrome, Edge, Firefox; with Lunta for Mac, Windows or Linux):** with the
  [browser extension](#browser-extension-chrome-edge-firefox-mac-windows-linux) installed, every Google Docs
  document has a **Lunta** button at the bottom right. Click it, **Connect Google account** (once), click in your
  text, search, **Insert Citation**. Google is still reviewing Lunta's access to Google Docs; until then it shows
  an "unverified app" warning: click **Continue**. The older Apps Script route (**Extensions › Apps Script**, the
  two files from Lunta's Citations window) keeps working, also in Safari.

**Write first, cite later.** Type a placeholder where a citation goes and keep writing: `(Langseth et al. 2025)`,
`(Langseth et al., 2025; Smith 2019)`, `[Langseth 2025 spatial]` (words after the year help find the paper) or
`{Langseth 2025}`. Then **Resolve Citations…** in the panel lists them, each with the papers Lunta proposes: from
your library first, else from Crossref. Lunta proposes, you decide: **Confirm** (or pick another, **Search…**,
**Skip**) one by one, or **Confirm All Exact Matches** for those with exactly one paper in your library that
fits. Only then does a placeholder become a citation (a paper not yet in your library is added to it), and the
reference list updates. Ordinary brackets like "(see Fig. 2)" or "(n = 2025)" are left alone.

**Moving a manuscript from EndNote, Zotero or Mendeley.** Open it and click **More** › **Convert Citations
from Zotero, EndNote or Mendeley…** in Lunta's Word panel (in Google Docs: **More** › **Convert Citations from
Zotero…**). Lunta reads
the citations those programs left in the document (with their pages, prefixes and suffixes), finds the papers in
your library and lists those it would add: "12 citations, 34 papers: 30 in your library, 4 to add" (and those
found only by a similar title, to untick if one is another paper). Nothing
changes until you click **Convert**; then the citations become Lunta's, the old bibliography Lunta's, and Update
All formats them. A citation whose papers can't all be found stays as it was and is listed. Keep a copy of the
document first (File › Save a Copy in Word; Google Docs keeps the old version in its version history).

More: [Lunta Citations](https://getlunta.app/support.html).

### LaTeX and Overleaf

Every paper has a citation key (`Kukanja2024cellular`) that never changes on its own, also when you edit the
title or authors, and is the same on all your devices. You see it, and can change it, in the paper's details.

- **Copy \cite:** right-click papers, **Copy \cite{…}** (several papers: one `\cite{a,b,c}`). On iPhone and
  iPad it is in the paper's menu (touch and hold). The BibTeX entries use the same keys (**Cite › BibTeX**, or
  **Share**).
- **A .bib file that stays up to date (Mac, Windows, Linux):** right-click a folder or **All Papers**, **Keep
  BibTeX File Updated…**, and choose where to save it. Lunta rewrites the file whenever papers in the folder are
  added, removed or edited. To stop, right-click it again.
- **An existing LaTeX project:** **File › Import BibTeX (Keep Citation Keys)…** (Mac, or a folder's menu;
  on iPhone and iPad **+ › Import BibTeX (Keep Citation Keys)**) reads the project's .bib into a folder. Each
  entry is looked up (DOI, arXiv, Crossref) and keeps its key, so `\cite{…}` in the document keeps working;
  software and web pages are kept as written. Then keep the folder's BibTeX file updated and use it in the
  project. A report lists what was found and where the .bib and the published record differ.
- **Write first, cite later:** write `\cite{?langseth2025}` (or `\cite{langseth2025?}`; words after the year as
  hints: `\cite{?langseth2025spatial}`), `(Langseth et al. 2025)` or `[Langseth 2025 spatial]` where a citation
  goes. Then **File › Resolve Citations in a .tex File…** (Mac, or a folder's menu; Windows and Linux: **+** or a
  folder's menu) lists them with the papers Lunta proposes. Confirm or skip each one, choose the folder whose
  BibTeX file Lunta keeps, and **Write**: the papers go into that folder (added to your library if they weren't),
  the .tex gets their keys (`\cite{Langseth2025spatial}`), the original is kept as `.tex.bak`, and the .bib is
  updated. With Overleaf: download the project (or use its Git or Dropbox sync), resolve the .tex, upload it.
- **Entry types:** conference papers are `@inproceedings`, preprints `@misc` with the arXiv id, reports
  `@techreport`, and so on, as LaTeX users expect; titles in capitals come out in title case. Web pages
  and blog posts are `@misc` with the address and the day you read it both ways: `howpublished`
  (`Site, \url{…}`) and `note = {Accessed 2026-11-21}` for BibTeX styles, `url` and `urldate` for
  biblatex (biblatex also prints the first two: drop them in your copy if that's one too many).
- **Overleaf:** save the .bib file in Dropbox and link the project to Dropbox, or in the project's Git
  repository (Overleaf's Git sync) and push. Without either, upload the .bib file to the project
  (**Upload › From your computer**) and upload it again when it changes.

### AI agents (MCP)

Claude and other AI agents can search, read, cite and highlight in your library through Lunta's MCP server:
see [docs/development.md](docs/development.md#ai-agents-mcp).

## Remaking reading views

Lunta's converters keep improving (for example, from 1.0.6 reference lists and tables in PDFs are found far
more reliably). A reading view is made once, when the paper is added, so older papers keep the view they got
then. To give a paper the latest one, choose **Remake Reading View…**: on the Mac in the paper's right-click
menu (select several, or ⌘A in a folder or tag, to remake them together) or the reader's ⋯ button, on iPhone and
iPad in the reader's ⋯ menu or Paper Info, on Windows and Linux in the right-click menu, on Android in Paper
info's ⋯ menu. Lunta asks first, and keeps the current view if a new one can't be made. The new view syncs to
your other devices. Your highlights and notes are
kept and found again in the new text; any that can't be placed are marked in the paper's Highlights list.

## Sync

The first time you open Lunta on a Mac, iPhone or iPad, it asks where your library should live:

- **iCloud Drive** (recommended if all your devices are Apple's): the Mac, iPhone and iPad sync by
  themselves. If your iCloud already has a Lunta library (from your other Apple devices), Lunta opens
  it without asking.
- **Google Drive** (if you also use Android, Windows or Linux, or can't use iCloud, e.g. on a managed work
  Mac): the library is kept on the device and synced with a *Lunta* folder in your Google Drive while
  Lunta is open (at start, every few minutes, and soon after a change). On iPhone and iPad a paper's PDF
  and reading view stay in Drive until you open it (**Download papers when you open them** in Library
  Storage; off by default on the Mac). It uses space in your Google Drive (free accounts have 15 GB, shared
  with Gmail and Photos). Sign in with Google when asked: Lunta asks only for the files it makes itself
  (its *Lunta* folder), not the rest of your Drive. If you signed in with Lunta 1.2 or earlier, choose
  **Sign In Again** in Library Storage after the first sync with 1.3.
- **Only on this device:** no syncing.

Change it later in **Lunta › Settings › Library › Change…** on the Mac, or **Library Storage…** at the
end of the library's list on iPhone and iPad. Moving copies the library to the new place and leaves the
old copy where it was.

- **Android, Windows and Linux** sync through the *Lunta* folder in Google Drive.
- **iCloud and Android together:** keep the library in iCloud and let a Mac copy it both ways with Google
  Drive (**Lunta › Also Sync with Google Drive…**), or put every device on Google Drive.

## Back up, restore and export

iCloud and Google Drive sync a deletion to every device, so Lunta keeps its own copy as well. Once a day
it saves a **snapshot** of your library's changes on this device only (never in the synced folder):
papers and their details, tags, folders, highlights, notes, reading positions and Pencil drawings, not
the PDFs. The last 14 days are kept, and a day with no changes makes none.

On Windows, Linux and Android, open **Settings › Back Up & Restore…**. On the Mac, use
**Lunta › Back Up & Restore…** or Settings. On iPhone and iPad, choose **Back Up & Export…**
in the library's list.

- **Restore** shows what a snapshot would bring back, then merges it into your
  library. Papers deleted since come back (a paper deleted for good as a restored copy, with its
  highlights, notes, tags and folders; Find PDF gets its PDF again), and deleted highlights, folders and
  tags come back. Nothing in your library is changed or removed, and **Undo Restore** takes it back.
- **Export Library…** writes one folder wherever you choose. It contains the PDFs in your folders,
  `library.bib` and `library.ris`, a Markdown file of each paper's highlights and notes, and a complete
  copy of the library. You can also export from **File** on the Mac or **Import ▾** on Windows and Linux.
  **Restore from a Folder…** brings such an export back, on this or another device.

## A free OpenAlex key (recommended at universities)

New for You, Discover and Find PDF look up papers in [OpenAlex](https://openalex.org). Without a key, OpenAlex
gives each **network** a small daily allowance shared by everyone on it; on a university or hospital network
it can run out, and New for You may then miss papers until it renews at midnight UTC. A free personal key
gives you ten times the allowance, your own. **Use your university or work email**: OpenAlex limits new accounts
from Gmail, iCloud, Outlook and the like, and may turn them away.

In Lunta: **New for You** › settings (the sliders button) › **OpenAlex** › **Get a Free Key…**, enter your
university email and click the link OpenAlex sends you; Lunta keeps the key for all your devices. Or by hand:

1. Sign up at [openalex.org/signup](https://openalex.org/signup) with your university email and confirm it.
2. Copy your key from [openalex.org/settings/api-key](https://openalex.org/settings/api-key).
3. In Lunta: **New for You** › settings (the sliders button) › **OpenAlex**, and paste it.

Each person gets their own key (OpenAlex asks that one key isn't shared by many people). It is kept with New
for You's settings in your own library, so your devices share it, and is sent only to OpenAlex.

## A free OpenAlex key (recommended at universities)

New for You, Discover and Find PDF look up papers in [OpenAlex](https://openalex.org). Without a key, OpenAlex
gives each **network** a small daily allowance shared by everyone on it; on a university or hospital network
it can run out, and New for You may then miss papers until it renews at midnight UTC. A free personal key
gives you ten times the allowance, your own. **Use your university or work email**: OpenAlex limits new accounts
from Gmail, iCloud, Outlook and the like, and may turn them away.

1. Sign up at [openalex.org/signup](https://openalex.org/signup) with your university email and confirm it.
2. Copy your key from [openalex.org/settings/api-key](https://openalex.org/settings/api-key).
3. In Lunta: **New for You** › settings (the sliders button) › **OpenAlex**, and paste it.

Each person gets their own key (OpenAlex asks that one key isn't shared by many people). It is kept with New
for You's settings in your own library, so your devices share it, and is sent only to OpenAlex.

## Help and development

- Questions, bugs and ideas: [GitHub Issues](https://github.com/christoffermattssonlangseth/lunta/issues).
- Privacy: [Lunta collects nothing](https://getlunta.app/app-privacy.html).
- Building from source, architecture and sync design: [docs/development.md](docs/development.md).

## License

MIT, see [LICENSE](LICENSE).

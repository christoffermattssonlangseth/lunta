# Bringing your library to Lunta

Lunta imports from any reference manager that can export **BibTeX (.bib)** or **RIS (.ris)**: Zotero,
Mendeley, ReadCube Papers, EndNote, Paperpile, JabRef, BibDesk and others. Titles, authors, DOIs, tags and
notes come along; duplicates (same DOI, or the same title) are merged rather than added twice. **Zotero**
can also be imported directly on a Mac, Windows or Linux computer, with its collections, PDFs and
highlights (see [Zotero](#zotero)).

Import in **Lunta for Mac** (**File › Import from Mendeley, ReadCube, EndNote… (BibTeX / RIS)**, ⇧⌘I), on
**iPhone and iPad** (**+ › Import Library**, also in the list of folders), on **Windows and Linux**
(**Import ▾ › Import Library…**, Ctrl+Shift+I, also under **Settings ▾**) or on **Android** (**+ › Import
library**, also in Settings). The library then syncs to your other devices: through iCloud between Apple
devices, through Google Drive to and from Android, Windows and Linux (see
[Using Lunta on several devices](#using-lunta-on-several-devices)).

**On iPhone and iPad**, export on your computer as below, put the export's folder in iCloud Drive (or zip
it, Finder › Compress, and AirDrop the ZIP), then tap **+ › Import Library** and choose the folder, the ZIP,
or just the .bib or .ris file (which brings no PDFs: the file alone doesn't give access to the files next
to it). Lunta finds the export in the folder, takes the PDFs it names, and matches the folder's other PDFs
to the papers by DOI or title, so there is no separate folder step. **+ › Import Folder of PDFs** matches a
folder of PDFs to the papers already in Lunta.

**On Windows and Linux**, **Import ▾ › Import Library…** asks whether to choose the export's folder (the
one Zotero's "Export Files" makes) or a file: the .bib or .ris, or a ZIP of the folder. As on iPhone, Lunta
finds the export in the folder, takes the PDFs it names (from their paths on this computer, next to the
export, or, for an export made on another computer, by their last folders, `storage/AB12CD/paper.pdf`) and
matches the folder's other PDFs by DOI or title. Then it asks whether to put the papers in a folder, imports
them with the progress in the status bar, and shows what came in ("Added 312 papers, merged 4 with papers
already in Lunta, 280 PDFs."). Reading views are made afterwards in the background, one paper after another
(the status bar counts them). **Import ▾ › Import Folder of PDFs…** matches a folder of PDFs to the papers
already in Lunta, and **Make Missing Reading Views** makes the ones still missing.

You can also choose **Open with › Lunta** in Windows Explorer or your Linux file manager, or drop
several PDFs, `.bib` and `.ris` files together on the library window. Each export gets its own folder
question and import report. Cancelling one skips just that file. If Lunta is already running, the files
go to its open window. With the Linux AppImage, run it once from its permanent location for paper links,
and integrate it with your desktop if it doesn't appear in **Open with**.

**On Android**, put the export's folder on the phone (Downloads) or in Google Drive, or zip it, then tap
**+ › Import library (Zotero, Mendeley…)** (also in Settings) and **Choose folder** or **Choose file** (the
ZIP, or the .bib or .ris file alone, which brings no PDFs). Lunta copies what it needs into its cache,
imports as above, asks about the folder and shows the summary; reading views are made afterwards while
Lunta is open. Android can also send papers on as BibTeX or RIS: a paper's **⋯ › Share as BibTeX** (or
RIS), or the share button above a list (a folder, a tag, a search) for all the papers in it.

On the Mac, the import asks three things:

1. **The export file** (.bib or .ris).
2. **Optionally, a folder of PDFs.** Lunta matches each PDF to its paper by the DOI printed in it, or by
   finding the paper's title on the first pages. PDFs that match nothing are listed, not added.

3. **Whether to put the papers in a folder.** Exports don't include your folders, so to keep a
   collection, export it on its own and import it into a folder of the same name (Lunta suggests the
   file's name: `Thesis.bib` goes into a *Thesis* folder). Repeat for each collection. Papers that are in
   several collections end up in several folders, not duplicated.

After the import, Lunta makes a reading view for every paper it has a PDF or an open version of. For papers
without a PDF, **File › Find Missing PDFs** fetches legal open-access copies (PubMed Central, Europe PMC,
arXiv, publishers' open versions). A published paper is never given its preprint instead.

Menu names in the other apps vary a little between versions.

## Zotero

### Directly, on a Mac, Windows or Linux computer

**File › Import from Zotero…** on the Mac, **Import ▾ › Import from Zotero…** on Windows and Linux. Lunta
finds Zotero's data folder (the one Zotero's settings name, else `Zotero` in your home folder); if yours is
elsewhere, **Choose Another Folder…** and pick the folder with `zotero.sqlite` in it (Zotero shows it under
**Settings › Advanced › Files and Folders**). Lunta reads a copy of Zotero's database: nothing in Zotero is
changed. Then **Import**; the progress shows as it goes, and a report at the end says what came across.

What comes across:

- **Papers**, with their details, matched to papers already in Lunta by DOI, other ids or title (so
  nothing is added twice).
- **Collections** as folders, nested as in Zotero; a paper in several collections is in several folders.
- **Tags**: your own; Zotero's automatic tags (the publisher's keywords) only with **Include automatic
  tags**.
- **Notes** (Zotero's notes under a paper) as the paper's notes.
- **The PDF** of each paper (the first one, for a paper that has none in Lunta yet): files stored by
  Zotero and linked files, also those under Zotero's base folder for linked files. Further PDFs of a paper
  are listed in the report, not attached.
- **Highlights and underlines made in Zotero's reader** (Zotero 6 and later), with their comment and
  colour (the nearest of Lunta's four), as highlights on the PDF. Zotero's sticky notes and text boxes
  become notes on the paper beginning "Page N:". They come only from the PDF that is the paper's PDF in
  Lunta (the one the import copied, or one byte for byte the same), since Lunta finds them by their words
  in that file. A paper that already had another PDF in Lunta keeps it, and the highlights made in
  Zotero's PDF wait: the report counts them and names the papers. To bring them, give the paper Zotero's
  PDF (**Replace PDF…**) and import again.
- **Group libraries** only with **Include group libraries**: each group's papers go into a folder named
  after the group.

Reading views are made afterwards in the background, as after any import. Importing again is safe: only
what is new comes in, and the report counts the rest as already in your library. Papers you deleted in
Lunta since the last import are not added again.

Limits:

- Drawings (ink) and image (area) annotations are skipped, and so are annotations in EPUBs and web
  snapshots. The report counts them.
- Items in Zotero's trash, standalone notes and standalone files are skipped.
- PDFs that aren't on this computer (Zotero synced only the details, or the file has moved) are counted
  as missing; open them once in Zotero to download them, then import again.
- **On Windows, close Zotero first**: Windows may not let Lunta copy the database while Zotero has it open.
  (On the Mac and Linux a running Zotero is fine.)
- **iPhone, iPad and Android** can't reach Zotero's folder: import on your computer and the library syncs
  to them (or export from Zotero as below and import the export on the device).

### Through an export (any device)

1. **File › Export Library…**, format **BibTeX**, and tick **Export Files**.
2. Zotero writes a folder with the .bib file and a `files` folder with the PDFs.
3. In Lunta, choose the .bib file (on iPhone, iPad, Windows, Linux and Android, choose the whole folder).
   The PDFs are found from the paths in the export; if any are missed on the Mac, choose the same export
   folder when Lunta asks for a folder of PDFs.

Zotero's notes and tags come along. To keep a collection, right-click it › **Export Collection…** and
import it into a folder of the same name.

## Mendeley

**Mendeley Reference Manager** (the current app):

1. Select all papers (⌘A), then **File › Export…** (or right-click › Export) and save as **BibTeX**.
2. In Lunta, choose the .bib file and skip the folder step.
3. The export doesn't include the PDFs. Use **File › Find Missing PDFs** for open-access papers. For the
   rest, if you have the PDFs in a folder, use **File › Import Folder of PDFs…** to attach them.

**Mendeley Desktop** (the older app): **File › Export…** as BibTeX. If your Mendeley setup stores PDF
paths in the export, Lunta copies the PDFs automatically. Otherwise choose Mendeley's PDF folder (set
under Tools › Options › File Organizer) when Lunta asks for a folder of PDFs.

## ReadCube Papers

1. Select all papers, then **Export › BibTeX** (or RIS).
2. Also choose **Export PDFs** to save the PDFs to a folder.
3. In Lunta, choose the .bib file, then that PDF folder.

## EndNote

1. **File › Export…**, output style **RefMan (RIS) Export**, save as .ris (or .txt and rename to .ris).
2. EndNote keeps PDFs in the library's `.Data/PDF` folder, next to the `.enl` file.
3. In Lunta, choose the .ris file, then the `.Data/PDF` folder.

## Paperpile

1. **Settings › Export**, BibTeX, whole library.
2. Paperpile stores PDFs in a **Paperpile** folder in your Google Drive. Download it (or use Google Drive
   for desktop) and choose it when Lunta asks for a folder of PDFs.

## JabRef, BibDesk and other BibTeX libraries

Choose your .bib file directly. File links in the entries (JabRef's `file`, BibDesk's `bdsk-file`) are
followed and the PDFs copied in.

## Just a folder of PDFs

**Import Folder of PDFs…** (in **File** on the Mac, **Import ▾** on Windows and Linux) matches PDFs to
papers already in Lunta. To add new papers, drop the PDFs together on the library window. On the Mac
you can also use **File › Add PDF…**.

On Windows and Linux, drop a single PDF on empty space to add it as a paper. Drop it on a paper, its
details or its reader to attach it to that paper. Lunta asks before replacing an existing PDF.
For a confidential manuscript, use **Import ▾ › Add PDF Without Online Lookups…** instead.

Lunta looks up the paper's details using its DOI. If there's no DOI, Lunta checks for an arXiv stamp
or an **arXiv:** ID near the top of the first page. It looks up the preprint by that ID and tries
arXiv's HTML first, then ar5iv, so equations and tables can be read as text. If neither is available,
Lunta makes the reading view from the PDF. A journal DOI takes priority over an arXiv stamp.
On the Mac, Lunta can also look up a paper by title when it finds neither identifier.

## Using Lunta on several devices

- **Mac, iPhone and iPad:** the library is kept in your iCloud Drive and syncs by itself. Nothing to set
  up beyond being signed in to iCloud.
- **Android, Windows and Linux:** these use a **Lunta** folder in your Google Drive. Sign in with your
  Google account in the app.
- **Mixing them (e.g. a Mac and an Android phone):** on the Mac, open **Lunta › Google Drive for
  Android…** and connect the same Google account. The Mac then keeps the iCloud library and the Google
  Drive folder in sync both ways: papers, highlights, notes, stars, Must Read and reading positions.
  The Mac passes changes on while Lunta is open on it (every few minutes), so changes made on the phone
  reach your other devices once the Mac has synced.
- **Only Android, Windows or Linux (no Mac):** Google Drive is all you need.

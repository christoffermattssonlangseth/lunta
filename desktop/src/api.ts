// Typed calls into the Rust backend (src-tauri/src/lib.rs), which calls the core directly.
import { invoke } from '@tauri-apps/api/core';
import type { Launch } from './launch';

export interface PaperMeta {
  title: string; authors: string[]; date: string; journal: string; volume: string; issue: string;
  pages: string; publisher: string; doi: string; pmid: string; pmcid: string; arxiv: string; url: string;
  abstract_text: string; keywords: string[]; license: string;
  /** Crossref's work type ("journal-article", "proceedings-article", "book-chapter", "posted-content"…), "" if unknown. */
  work_type?: string;
  /** The book series of a chapter or proceedings paper ("Lecture Notes in Computer Science"). */
  series?: string;
  /** Set on the list's papers (`list`): their abstract is left out, `abstract_text` is empty for
   *  that. `paper` gives the paper whole: show, summarize or edit that one. */
  abstract_left_out?: boolean;
}
export interface Paper {
  id: string; meta: PaperMeta; year: string; added: number; has_pdf: boolean; has_epub: boolean;
  read: boolean; starred: boolean; must_read: boolean; keep_from_ai: boolean; no_lookups: boolean; collections: string[]; tags: string[]; annotation_count: number;
  /** Citation key for LaTeX: fixed, unique, the same on every device. */
  cite_key: string;
  /** A natural-voice narration made on the Mac (narration.m4a + narration.json) is here. */
  has_audio?: boolean;
}
export interface Row { paper: Paper; snippet: string; }
export interface SearchProgress { done: number; total: number; }
/** A paper in Recently Deleted: when it was deleted, and when it is deleted for good (Unix ms). */
export interface TrashedPaper { paper: Paper; trashed_at: number; purge_at: number; }
export interface Folder { id: string; name: string; parent: string | null; paper_count: number; }
export interface Sidebar { all: number; starred: number; must_read: number; unread: number; trashed: number; remakes: Record<string, string>; folders: Folder[]; tags: string[]; smart: [string, string][]; }
export interface Info { library: string | null; opened: boolean; error: string | null; device_id: string; device_label: string; storage: 'drive' | 'folder'; }
export interface Source { kind: 'all' | 'starred' | 'must_read' | 'unread' | 'folder' | 'tag' | 'smart' | 'foryou' | 'trash'; id?: string; }
export interface TocItem { title: string; level: number; anchor: string; }
export interface Book { path: string; toc: TocItem[]; }
export interface Annotation {
  id: string; paper_id: string; kind: 'Highlight' | 'Underline' | 'Note' | 'FigureMark' | 'Explanation'; color: string; location: string;
  position: string; quote: string; prefix: string; suffix: string; note: string; created: number; modified: number;
  /** A PDF highlight's place on its pages (the Apple apps'): kept as it is when the highlight is saved again. */
  spans?: string;
}
/** A language model's explanation of a passage (Explain on the Mac and iPhone, Explain.swift): its text is
 *  the note, and its `color` is the model that wrote it, not a colour. One that quotes nothing is the
 *  paper's own summary. */
export const isExplanation = (a: Annotation) => a.kind === 'Explanation' && a.quote.trim() !== '';
export interface PageSelection { quote: string; prefix: string; suffix: string; start: number; }
export type CiteStyle = 'apa' | 'harvard' | 'chicago' | 'cell' | 'mla' | 'vancouver' | 'ieee' | 'ama' | 'nature' | 'science' | 'pnas' | 'acs' | 'bibtex' | 'latex' | 'ris';

export const api = {
  takeLaunches: () => invoke<Launch[]>('take_launches'),
  addPdf: (path: string) => invoke<{ paper: Paper; note: string | null; kept_other_pdf: boolean }>('add_pdf', { path }),
  info: () => invoke<Info>('app_info'),
  chooseLibrary: (path: string) => invoke<void>('choose_library', { path }),
  refresh: () => invoke<boolean>('refresh'),
  sidebar: () => invoke<Sidebar>('sidebar'),
  /** Damaged records in the library's change logs (the file in ops/, its line from 1), as of the last refresh. */
  logProblems: () => invoke<{ log: string; line: number }[]>('log_problems'),
  searchProgress: () => invoke<SearchProgress | null>('search_progress'),
  list: (source: Source, query: string, sort: string) => invoke<Row[]>('list', { source, query, sort }),
  paper: (id: string) => invoke<Paper | null>('paper', { id }),
  setRead: (id: string, read: boolean) => invoke<void>('set_read', { id, read }),
  setStarred: (id: string, starred: boolean) => invoke<void>('set_starred', { id, starred }),
  setMustRead: (id: string, mustRead: boolean) => invoke<void>('set_must_read', { id, mustRead }),
  setKeepFromAi: (id: string, keep: boolean) => invoke<void>('set_keep_from_ai', { id, keep }),
  markOpened: (id: string) => invoke<void>('mark_opened', { id }),
  setTag: (id: string, tag: string, present: boolean) => invoke<void>('set_tag', { id, tag, present }),
  setMembership: (folder: string, id: string, present: boolean) => invoke<void>('set_membership', { folder, id, present }),
  createFolder: (name: string, parent: string | null) => invoke<string>('create_folder', { name, parent }),
  renameFolder: (id: string, name: string) => invoke<void>('rename_folder', { id, name }),
  moveFolder: (id: string, parent: string | null) => invoke<void>('move_folder', { id, parent }),
  deleteFolder: (id: string) => invoke<void>('delete_folder', { id }),
  /** To Recently Deleted (its files kept until it is deleted for good). */
  deletePaper: (id: string) => invoke<void>('delete_paper', { id }),
  /** Recently Deleted, the latest first. */
  trashedPapers: () => invoke<TrashedPaper[]>('trashed_papers'),
  restorePaper: (id: string) => invoke<Paper>('restore_paper', { id }),
  /** Deletes for good, its files too, on every device. */
  deletePaperNow: (id: string) => invoke<void>('delete_paper_now', { id }),
  cite: (ids: string[], style: CiteStyle) => invoke<string>('cite', { ids, style }),
  /** Copy with Citation: “quote” (Smith et al., 2021) and the paper's lunta:// link (`annotation`: a highlight's id, or ''). */
  quoteWithCitation: (id: string, quote: string, annotation = '') => invoke<string>('quote_with_citation', { id, quote, annotation }),
  setCiteKey: (id: string, key: string) => invoke<string>('set_cite_key', { id, key }),
  /** .bib files kept up to date on this device: '*' (all papers) or folder id -> path. */
  bibFiles: () => invoke<Record<string, string>>('bib_files'),
  setBibFile: (source: string, path: string | null) => invoke<void>('set_bib_file', { source, path }),
  updateBibFiles: () => invoke<Record<string, string>>('update_bib_files'),
  notesFolder: () => invoke<string | null>('notes_folder'),
  setNotesFolder: (path: string | null) => invoke<void>('set_notes_folder', { path }),
  updateNotesFolder: () => invoke<string>('update_notes_folder'),
  /** Add PDF Without Online Lookups…: a new paper, kept away from AI, nothing about it looked up online. */
  addProtectedPdf: (path: string) => invoke<{ paper: Paper; note: string | null; existing: boolean; adding: boolean }>('add_protected_pdf', { path }),
  /** In the library at once (`adding`: its details, PDF and reading view come as "adding" events), or the one there (`existing`). */
  addPaper: (input: string) => invoke<{ paper: Paper; note: string | null; existing: boolean; adding: boolean }>('add_paper', { input }),
  retryAdd: (id: string, input: string) => invoke<void>('retry_add', { id, input }),
  /** Adds cut short when the app was closed go on ("adding" events); papers whose details weren't found, and why. */
  resumeAdds: () => invoke<{ resumed: string[]; problems: Record<string, string> }>('resume_adds'),
  citePaper: (doi: string, arxiv: string, reference?: string) => invoke<{ id: string | null; label: string }>('cite_paper', { doi, arxiv, reference: reference ?? null }),
  // the citation card in the PDF view (pdfcite.ts)
  pdfPrepareCitations: (id: string) => invoke<void>('pdf_prepare_citations', { id }),
  pdfReferenceAt: (id: string, page: number, x: number | null, y: number) => invoke<string | null>('pdf_reference_at', { id, page, x, y }),
  pdfReferenceForCitation: (id: string, text: string, offset: number) => invoke<string | null>('pdf_reference_for_citation', { id, text, offset }),
  lookupReference: (text: string) => invoke<{ doi: string; arxiv: string; in_library: string | null } | null>('lookup_reference', { text }),
  attachPdf: (id: string, path: string) => invoke<string | null>('attach_pdf', { id, path }),
  /** The "Replace PDF?" message: what replacing does to the highlights and drawings made in the PDF. */
  pdfReplaceWarning: (id: string, path: string) => invoke<string>('pdf_replace_warning', { id, path }),
  makeReadingView: (id: string, request?: string) => invoke<void>('make_reading_view', { id, request: request ?? null }),
  /** The paper's PDF is a scanned image with no text layer: Recognize Text is offered for it. */
  pdfIsScanned: (id: string) => invoke<boolean>('pdf_is_scanned', { id }),
  /** Recognize Text: the scanned PDF's pages read on this computer, then its reading view made from them. */
  recognizeText: (id: string) => invoke<void>('recognize_text', { id }),
  findPdf: (id: string) => invoke<string | null>('find_pdf', { id }),
  /** Find PDF, and without one where the paper is free to read (a site that doesn't let apps download its PDFs). */
  findPdfOrPage: (id: string) => invoke<{ source: string | null; readable_at: { url: string; label: string; note: string } | null }>('find_pdf_or_page', { id }),
  pdfBytes: (id: string) => invoke<ArrayBuffer>('pdf_bytes', { id }),
  openBook: (id: string) => invoke<Book>('open_book', { id }),
  annotations: (id: string) => invoke<Annotation[]>('annotations', { id }),
  addHighlight: (id: string, selection: PageSelection, color: string, note: string) =>
    invoke<Annotation>('add_highlight', { id, selection, color, note }),
  saveAnnotation: (annotation: Annotation) => invoke<Annotation>('save_annotation', { annotation }),
  deleteAnnotation: (paper: string, id: string) => invoke<void>('delete_annotation', { paper, id }),
  positionLatest: (id: string) => invoke<{ offset: number; device: string; mine: boolean; from: string | null } | null>('position_latest', { id }),
  positionSave: (id: string, offset: number) => invoke<void>('position_save', { id, offset }),
  /** The PDF's page last read on any device (0 is the first) and how far down it (`y`, 0 to 1);
   *  `from`: "your Mac", null if this device's; `ago`: "2 hours ago". */
  positionPageLatest: (id: string) => invoke<{ page: number; y: number; mine: boolean; from: string | null; ago: string } | null>('position_page_latest', { id }),
  positionPageSave: (id: string, page: number, y: number | null) => invoke<void>('position_page_save', { id, page, y }),
};

export interface SmartFolder {
  id: string; name: string; text: string; tag: string; folder: string; unreadOnly: boolean; starredOnly: boolean;
  yearFrom: string; yearTo: string; addedDays: number; pdf: 'any' | 'has' | 'missing'; highlightsOnly: boolean;
  /** What Lunta's checks found: retracted or corrected, or a preprint published since it was added. */
  updates?: 'flagged' | 'published';
}
export const smartApi = {
  list: () => invoke<SmartFolder[]>('smart_folders'),
  save: (folder: SmartFolder) => invoke<string>('save_smart_folder', { folder }),
  remove: (id: string) => invoke<void>('delete_smart_folder', { id }),
  count: (folder: SmartFolder) => invoke<number>('smart_count', { folder }),
};
export const metaApi = {
  update: (id: string, meta: PaperMeta) => invoke<void>('update_meta', { id, meta }),
  lookup: (input: string) => invoke<PaperMeta>('lookup_meta', { input }),
};

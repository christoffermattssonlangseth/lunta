use serde::{Deserialize, Serialize};

/// Bibliographic metadata for one paper.
#[derive(uniffi::Record, Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct PaperMeta {
    pub title: String,
    pub authors: Vec<String>,
    /// ISO date or year: "2024", "2024-03", "2024-03-12".
    pub date: String,
    pub journal: String,
    pub volume: String,
    pub issue: String,
    pub pages: String,
    pub publisher: String,
    pub doi: String,
    pub pmid: String,
    pub pmcid: String,
    pub arxiv: String,
    pub url: String,
    pub abstract_text: String,
    pub keywords: Vec<String>,
    pub license: String,
    /// What kind of work it is, in Crossref's words: "journal-article", "proceedings-article",
    /// "book-chapter", "book", "posted-content" (a preprint), "report", "dissertation",
    /// "dataset", "standard"… Empty when unknown (papers added before 1.0.9, or typed in):
    /// `worktype::kind` then infers it from the other details. For a book chapter or conference
    /// paper `journal` is the book's (proceedings') title.
    #[uniffi(default = "")]
    pub work_type: String,
    /// The book series a chapter or proceedings volume is in ("Lecture Notes in Computer Science").
    #[uniffi(default = "")]
    pub series: String,
    /// When a web page or blog post was read ("2026-11-21"), for the "Accessed" / "Retrieved"
    /// date citation styles give pages that can change. Set when one is added from its address;
    /// empty for papers.
    #[uniffi(default = "")]
    pub accessed: String,
    /// The abstract was left out of this copy (`abstract_text` is empty because of that, not
    /// because the paper has none): set on every paper `Library::papers` lists, which leaves
    /// abstracts out to keep the list small, and never stored. A meta saved back with it set
    /// and `abstract_text` still empty keeps the abstract the library has (`Library::update_meta`
    /// and every other write: `Inner::write_as`); one with an abstract typed in gets that. Only a
    /// meta from `Library::paper` (flag unset) can clear an abstract on purpose.
    #[uniffi(default = false)]
    #[serde(skip_serializing_if = "is_false")]
    pub abstract_left_out: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

impl PaperMeta {
    pub fn year(&self) -> String {
        self.date.chars().take(4).collect()
    }

    /// This meta as a list entry carries it: the abstract left out (`abstract_left_out`).
    pub fn without_abstract(mut self) -> Self {
        self.abstract_text = String::new();
        self.abstract_left_out = true;
        self
    }
}

/// A paper being added whose details, PDF or reading view are still to come (`Library::start_add`),
/// or whose details couldn't be found (`problem`: its page has Retry). Kept in the library's logs
/// (`OpKind::SetAdding`), so an add cut short by the app being closed goes on when it is opened
/// again (`Library::adds_to_resume`), and Retry is still there.
/// A damaged record in a device's change log (`Library::log_problems`).
#[derive(uniffi::Record, Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct LogProblem {
    /// The log file, in the library's "ops" folder ("<device>.jsonl").
    pub log: String,
    /// Its line number, from 1.
    pub line: u32,
}

#[derive(uniffi::Record, Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct PendingAdd {
    /// What it was added by: a DOI, PubMed ID, PMCID or arXiv id, a link, a title.
    pub input: String,
    /// Why its details couldn't be found; empty while it is being added.
    pub problem: String,
    /// The device adding it (the op's): only that one goes on with it, unless it is stale.
    #[serde(skip)]
    pub device: String,
    /// When it was started (or last taken up), Unix ms (the op's).
    #[serde(skip)]
    pub since: i64,
}

/// A paper a document cites, as the document keeps it: its id there and its details.
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct CitedPaper {
    pub id: String,
    pub meta: PaperMeta,
}

#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct Paper {
    pub id: String,
    pub meta: PaperMeta,
    /// Unix time in milliseconds.
    pub added: i64,
    pub modified: i64,
    pub has_pdf: bool,
    pub has_epub: bool,
    /// A rendered neural narration (narration.m4a + narration.json) exists.
    pub has_audio: bool,
    pub read: bool,
    pub starred: bool,
    /// On the Must Read list: to read soon. Leaves it when marked read (not when just opened).
    #[uniffi(default = false)]
    pub must_read: bool,
    pub collections: Vec<String>,
    pub tags: Vec<String>,
    pub annotation_count: u32,
    /// The paper's citation key for LaTeX (`\cite{Kukanja2024cellular}`): unique in the library and
    /// the same on every device; it stays put when the details are edited (`Library::set_cite_key`
    /// changes it). Empty for papers that aren't in the library.
    #[uniffi(default = "")]
    pub cite_key: String,
    /// Keep Away from AI (`Library::set_keep_from_ai`): a confidential paper, such as a manuscript
    /// under review. Agents never see it, and no AI model is given any of it.
    #[uniffi(default = false)]
    pub keep_from_ai: bool,
    /// Added without online lookups (`Library::add_protected_paper`): nothing is looked up for
    /// it (details, PDFs, connected papers, update checks, recommendations; `no_lookups_message`).
    #[uniffi(default = false)]
    pub no_lookups: bool,
}

/// A paper in Recently Deleted (`Library::trashed_papers`): out of the library on every device,
/// its files, highlights and notes kept until it is deleted for good.
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct TrashedPaper {
    pub paper: Paper,
    /// When it was moved there, Unix ms.
    pub trashed_at: i64,
    /// When it is deleted for good (`Library::purge_trash`), Unix ms: 30 days after.
    pub purge_at: i64,
}

#[derive(uniffi::Enum, Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnnotationKind {
    Highlight,
    Underline,
    Note,
    /// A region marked on a figure's image in the figure viewer (`location` "figure", `position`
    /// its `FigureRegion` as JSON; see `figmark`). Versions before 1.3 don't know this kind: they
    /// skip its ops when replaying the logs, as they skip any op they can't read.
    FigureMark,
    /// An explanation of a passage the reader found unclear, written by a language model and kept
    /// in the paper (the reading view only; not drawn on the PDF): anchored like a highlight
    /// (`location` "epub", `position`, `quote`, `prefix`, `suffix`), the explanation in `note` and
    /// the model that wrote it in `color` ("Apple Intelligence", "Qwen3 4B", "Claude Opus 5.5"…).
    /// Not the reader's own comment: Export Comments and outlines leave it out. Versions before it
    /// skip its ops, as they skip any op they can't read.
    Explanation,
}

/// A highlight or note. `location` and `position` are owned by the UI (e.g. "pdf:3" plus a JSON
/// list of rects, or "epub:ch05.xhtml" plus a text range); `quote`/`prefix`/`suffix` let an
/// annotation be re-anchored in either view if positions do not carry over.
#[derive(uniffi::Record, Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Annotation {
    pub id: String,
    pub paper_id: String,
    pub kind: AnnotationKind,
    pub color: String,
    pub location: String,
    pub position: String,
    pub quote: String,
    pub prefix: String,
    pub suffix: String,
    pub note: String,
    pub created: i64,
    pub modified: i64,
    /// A highlight made in the PDF: the text it covers on each page, as JSON
    /// `[[page, start, length], …]` (page from 0; start and length in UTF-16 units of the page's
    /// text as PDFKit gives it), so the PDF draws it where it was made, over a page break and on
    /// the right one of two pages with the same words. "" for other highlights and for those
    /// made before it was kept: the PDF finds them by their quote, as it also does when the
    /// spans no longer hold the quote (another version of the PDF). Optional in the logs:
    /// versions before it ignore it (and leave it out when they change the highlight, which is
    /// then found by its quote again).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    #[uniffi(default = "")]
    pub spans: String,
}

/// Where a figure mark is: the figure (as the reading view labels it, and its image) and the
/// region of that image, in the image's own coordinates from 0 to 1 (top left 0, 0), so it is the
/// same at every size and zoom. Kept as JSON in the mark's `position`; `figmark::place_figure_marks`
/// finds the figure again in a reading view made anew (by label and image name, the image's
/// content hash, or the label alone).
#[derive(uniffi::Record, Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct FigureRegion {
    /// The figure's label in the reading view ("Figure 3", "Extended Data Fig. 2"); "" for one
    /// without a label.
    pub figure: String,
    /// The figure's place among the reading view's figures (from 0) when it was marked.
    pub index: u32,
    /// The image's file name in the reading view ("fig3.jpg").
    pub image: String,
    /// The image file's content hash (`image_hash`).
    pub hash: String,
    /// The image's place among the figure's images (a figure in several images).
    pub image_index: u32,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// "rect" or "ellipse".
    pub shape: String,
    /// Where the figure is in the reading view's text (a UTF-16 offset, as a highlight's
    /// `position`): orders the mark among the highlights.
    pub start: u64,
}

#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct PaperCollection {
    pub id: String,
    pub name: String,
    pub parent: Option<String>,
    pub paper_count: u32,
}

#[derive(uniffi::Record, Clone, Debug)]
pub struct SearchHit {
    pub paper: Paper,
    /// Matching text with the hit wrapped in [ and ].
    pub snippet: String,
    pub score: f64,
}

#[derive(uniffi::Record, Clone, Debug, Default)]
pub struct PaperFilter {
    pub collection: Option<String>,
    pub tag: Option<String>,
    pub starred_only: bool,
    pub unread_only: bool,
    #[uniffi(default = false)]
    pub must_read_only: bool,
}

/// How `Library::papers` orders a list. Each key has one order (the apps turn it round for the
/// other): Added, Year and Highlights newest (most) first, the rest A to Z.
#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortKey {
    Added,
    Year,
    Title,
    FirstAuthor,
    /// By journal (a chapter's book, a conference paper's proceedings), A to Z; papers without
    /// one last. Within a journal by title.
    Journal,
    /// By citation key, A to Z.
    CiteKey,
    /// Most highlights and notes first; the same number newest added first.
    Highlights,
    /// Must Read first, then unread, then read; within each newest added first.
    Status,
}

#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    Pdf,
    Epub,
    Fulltext,
    /// Neural narration audio (AAC).
    Audio,
    /// Timing map for the narration: which paragraph plays when.
    AudioIndex,
}

impl FileKind {
    pub fn file_name(self) -> &'static str {
        match self {
            FileKind::Pdf => "paper.pdf",
            FileKind::Epub => "book.epub",
            FileKind::Fulltext => "fulltext.txt",
            FileKind::Audio => "narration.m4a",
            FileKind::AudioIndex => "narration.json",
        }
    }
}

#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileStatus {
    Missing,
    /// In the cloud but not downloaded to this device yet: iCloud, or the Google Drive folder of a
    /// library synced on demand (`Library::set_remote_files`).
    InCloud,
    Local,
}

#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum CitationStyle {
    Apa,
    Vancouver,
    Nature,
    Harvard,
    Chicago,
    Mla,
    Cell,
    Ieee,
    Ama,
    Science,
    Pnas,
    Acs,
}

/// A BibTeX field of a paper's own, as written in an imported .bib (`Library::bib_fields`).
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct BibField {
    pub name: String,
    pub value: String,
}

/// A citation style as the apps list it: `key` is what add-ins and agents pass ("apa").
#[derive(uniffi::Record, Clone, Debug)]
pub struct CitationStyleInfo {
    pub style: CitationStyle,
    pub key: String,
    pub name: String,
    /// Numbered references ([1], ¹) rather than author and year.
    pub numeric: bool,
}

impl CitationStyle {
    /// Every style, in the order menus show them: author–year first, then numbered.
    pub const ALL: [CitationStyle; 12] = [
        Self::Apa, Self::Harvard, Self::Chicago, Self::Cell, Self::Mla,
        Self::Vancouver, Self::Ieee, Self::Ama, Self::Nature, Self::Science, Self::Pnas, Self::Acs,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Apa => "apa", Self::Vancouver => "vancouver", Self::Nature => "nature", Self::Harvard => "harvard",
            Self::Chicago => "chicago", Self::Mla => "mla", Self::Cell => "cell", Self::Ieee => "ieee",
            Self::Ama => "ama", Self::Science => "science", Self::Pnas => "pnas", Self::Acs => "acs",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Apa => "APA 7", Self::Vancouver => "Vancouver", Self::Nature => "Nature", Self::Harvard => "Harvard",
            Self::Chicago => "Chicago (author-date)", Self::Mla => "MLA 9", Self::Cell => "Cell", Self::Ieee => "IEEE",
            Self::Ama => "AMA", Self::Science => "Science", Self::Pnas => "PNAS", Self::Acs => "ACS",
        }
    }

    pub fn numeric(self) -> bool {
        !matches!(self, Self::Apa | Self::Harvard | Self::Chicago | Self::Mla | Self::Cell)
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.key() == key.trim().to_lowercase())
    }
}

#[derive(Debug, thiserror::Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum CoreError {
    #[error("file error: {0}")]
    Io(String),
    #[error("database error: {0}")]
    Db(String),
    #[error("network error: {0}")]
    Network(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("{0}")]
    Invalid(String),
}

impl From<std::io::Error> for CoreError {
    fn from(e: std::io::Error) -> Self {
        CoreError::Io(e.to_string())
    }
}

impl From<rusqlite::Error> for CoreError {
    fn from(e: rusqlite::Error) -> Self {
        CoreError::Db(e.to_string())
    }
}

pub type Result<T> = std::result::Result<T, CoreError>;

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

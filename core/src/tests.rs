use super::*;

fn tmp() -> PathBuf {
    let d = std::env::temp_dir().join(format!("lunta-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn open(root: &PathBuf, device: &str) -> Arc<Library> {
    let cache = root.parent().unwrap().join(format!("{}-cache-{device}", root.file_name().unwrap().to_string_lossy()));
    Library::open(root.to_string_lossy().into(), cache.to_string_lossy().into(), device.into()).unwrap()
}

fn sample() -> PaperMeta {
    PaperMeta {
        title: "Cellular architecture of evolving neuroinflammatory lesions and multiple sclerosis pathology".into(),
        authors: vec!["Petra Kukanja".into(), "Christoffer M. Langseth".into(), "Gonçalo Castelo-Branco".into()],
        date: "2024-04-11".into(),
        journal: "Cell".into(),
        volume: "187".into(),
        issue: "8".into(),
        pages: "1990-2009".into(),
        doi: "10.1016/j.cell.2024.02.030".into(),
        ..Default::default()
    }
}

#[test]
fn two_devices_sync_through_shared_folder() {
    let root = tmp().join("lib");
    let mac = open(&root, "mac");
    let p = mac
        .add_paper(sample(), Some(b"%PDF-1.7 fake".to_vec()), None, Some("in situ sequencing of oligodendrocytes".into()))
        .unwrap();
    assert!(p.has_pdf && !p.has_epub);

    // the phone opens the same (synced) folder
    let phone = open(&root, "phone");
    assert_eq!(phone.full_papers(PaperFilter::default(), SortKey::Added).len(), 1);
    // full text is indexed in the background on the second device
    assert!(phone.search("oligodendrocytes".into(), 10).unwrap().is_empty());
    assert_eq!(phone.index_fulltext(50).unwrap(), 1);
    assert_eq!(phone.index_fulltext(50).unwrap(), 0);
    assert_eq!(phone.search("oligodendrocytes".into(), 10).unwrap().len(), 1);
    let a = phone
        .save_annotation(Annotation {
            id: String::new(),
            paper_id: p.id.clone(),
            kind: AnnotationKind::Highlight,
            color: "yellow".into(),
            location: "epub:ch05.xhtml".into(),
            position: "{}".into(),
            quote: "centrifugal manner".into(),
            prefix: String::new(),
            suffix: String::new(),
            note: "key result".into(),
            created: 0,
            modified: 0,
            spans: String::new(),
        })
        .unwrap();
    phone.set_tag(p.id.clone(), "MS".into(), true).unwrap();
    let col = phone.create_collection("KAW AI4S".into(), None).unwrap();
    phone.set_membership(col.id.clone(), p.id.clone(), true).unwrap();

    assert!(mac.refresh().unwrap());
    mac.reindex().unwrap();
    let anns = mac.annotations(p.id.clone());
    assert_eq!(anns.len(), 1);
    assert_eq!(anns[0].id, a.id);
    let mp = mac.paper(p.id.clone()).unwrap();
    assert_eq!(mp.tags, vec!["MS".to_string()]);
    assert_eq!(mp.collections, vec![col.id.clone()]);
    assert_eq!(mac.collections()[0].paper_count, 1);
    // annotation text is searchable on the other device
    assert_eq!(mac.search("\"key result\"".into(), 10).unwrap().len(), 1);
    // nothing new: refresh is a no-op
    assert!(!mac.refresh().unwrap());

    // later edit wins
    let mut m = sample();
    m.title = "Edited on the phone".into();
    std::thread::sleep(std::time::Duration::from_millis(5));
    phone.update_meta(p.id.clone(), m).unwrap();
    mac.refresh().unwrap();
    assert_eq!(mac.paper(p.id.clone()).unwrap().meta.title, "Edited on the phone");

    // delete propagates
    mac.delete_paper(p.id.clone()).unwrap();
    phone.refresh().unwrap();
    assert!(phone.full_papers(PaperFilter::default(), SortKey::Added).is_empty());
    assert!(phone.search("oligodendrocytes".into(), 10).unwrap().is_empty());
}

#[test]
fn duplicate_doi_attaches_instead_of_adding() {
    let root = tmp().join("lib");
    let lib = open(&root, "mac");
    let a = lib.add_paper(sample(), None, None, None).unwrap();
    let mut m2 = PaperMeta { doi: "https://doi.org/10.1016/J.CELL.2024.02.030".into(), ..Default::default() };
    m2.pmid = "38513664".into();
    let b = lib.add_paper(m2, None, Some(b"PK epub".to_vec()), None).unwrap();
    assert_eq!(a.id, b.id);
    assert!(b.has_epub);
    assert_eq!(b.meta.pmid, "38513664");
    assert_eq!(b.meta.title, sample().title);
    assert_eq!(lib.full_papers(PaperFilter::default(), SortKey::Added).len(), 1);
}

#[test]
fn full_text_search_with_snippets() {
    let root = tmp().join("lib");
    let lib = open(&root, "mac");
    lib.add_paper(sample(), None, None, Some("We used in situ sequencing to map oligodendrocyte states across lesions.".into())).unwrap();
    let mut other = sample();
    other.doi = "10.1/xyz".into();
    other.title = "Optimal transport for single cells".into();
    lib.add_paper(other, None, None, Some("Wasserstein distances between distributions.".into())).unwrap();

    let hits = lib.search("oligodendro".into(), 10).unwrap();
    assert_eq!(hits.len(), 1);
    assert!(hits[0].snippet.contains('['), "snippet: {}", hits[0].snippet);
    assert_eq!(lib.search("transport wasserstein".into(), 10).unwrap().len(), 1);
    assert_eq!(lib.search("Gonçalo".into(), 10).unwrap().len(), 2); // author field, diacritics
    assert_eq!(lib.search("goncalo".into(), 10).unwrap().len(), 2);
    assert!(lib.search("\"no such phrase\"".into(), 10).unwrap().is_empty());
    assert!(lib.search("   ".into(), 10).unwrap().is_empty());
    assert!(lib.search("AND OR (".into(), 10).is_ok());
}

#[test]
fn citations_and_exports() {
    let p = Paper {
        id: "x".into(),
        meta: sample(),
        added: 0,
        modified: 0,
        has_pdf: false,
        has_epub: false,
        has_audio: false,
        read: false,
        starred: false,
        must_read: false,
        collections: vec![],
        tags: vec![],
        annotation_count: 0,
        cite_key: String::new(),
        keep_from_ai: false, no_lookups: false,
    };
    let bib = export::bibtex(&[p.clone(), p.clone()]);
    assert!(bib.contains("@article{Kukanja2024cellular,"), "{bib}");
    assert!(bib.contains("@article{Kukanja2024cellulara,"));
    assert!(bib.contains("author = {Kukanja, Petra and Langseth, Christoffer M. and Castelo-Branco, Gon{\\c{c}}alo}"));
    assert!(bib.contains("pages = {1990--2009}"));
    let ris = export::ris(&[p.clone()]);
    assert!(ris.contains("AU  - Langseth, Christoffer M.\r\n") && ris.contains("SP  - 1990\r\n") && ris.contains("EP  - 2009"));
    assert_eq!(
        export::citation(&p, CitationStyle::Vancouver),
        "Kukanja P, Langseth CM, Castelo-Branco G. Cellular architecture of evolving neuroinflammatory lesions and multiple sclerosis pathology. Cell. 2024;187(8):1990-2009. doi:10.1016/j.cell.2024.02.030"
    );
    let apa = export::citation(&p, CitationStyle::Apa);
    assert!(apa.starts_with("Kukanja, P., Langseth, C. M., & Castelo-Branco, G. (2024)."), "{apa}");
    let nat = export::citation(&p, CitationStyle::Nature);
    assert!(nat.starts_with("Kukanja, P., Langseth, C. M. & Castelo-Branco, G. Cellular"), "{nat}");
    assert_eq!(export::split_name("Ludwig van Beethoven"), ("van Beethoven".into(), "Ludwig".into()));
    for (style, want) in [
        (CitationStyle::Harvard, "Kukanja, P., Langseth, C.M. and Castelo-Branco, G. (2024) ‘Cellular architecture of evolving neuroinflammatory lesions and multiple sclerosis pathology’, *Cell*, 187(8), pp. 1990–2009. Available at: https://doi.org/10.1016/j.cell.2024.02.030."),
        (CitationStyle::Chicago, "Kukanja, Petra, Christoffer M. Langseth, and Gonçalo Castelo-Branco. 2024. “Cellular architecture of evolving neuroinflammatory lesions and multiple sclerosis pathology.” *Cell* 187 (8): 1990–2009. https://doi.org/10.1016/j.cell.2024.02.030."),
        (CitationStyle::Mla, "Kukanja, Petra, et al. “Cellular architecture of evolving neuroinflammatory lesions and multiple sclerosis pathology.” *Cell*, vol. 187, no. 8, 2024, pp. 1990–2009, https://doi.org/10.1016/j.cell.2024.02.030."),
        (CitationStyle::Cell, "Kukanja, P., Langseth, C.M., and Castelo-Branco, G. (2024). Cellular architecture of evolving neuroinflammatory lesions and multiple sclerosis pathology. Cell *187*, 1990–2009. https://doi.org/10.1016/j.cell.2024.02.030."),
        (CitationStyle::Ieee, "P. Kukanja, C. M. Langseth, and G. Castelo-Branco, “Cellular architecture of evolving neuroinflammatory lesions and multiple sclerosis pathology,” *Cell*, vol. 187, no. 8, pp. 1990–2009, 2024, doi: 10.1016/j.cell.2024.02.030."),
        (CitationStyle::Ama, "Kukanja P, Langseth CM, Castelo-Branco G. Cellular architecture of evolving neuroinflammatory lesions and multiple sclerosis pathology. *Cell*. 2024;187(8):1990-2009. doi:10.1016/j.cell.2024.02.030"),
        (CitationStyle::Science, "P. Kukanja, C. M. Langseth, G. Castelo-Branco, Cellular architecture of evolving neuroinflammatory lesions and multiple sclerosis pathology. *Cell* **187**, 1990–2009 (2024)."),
        (CitationStyle::Acs, "Kukanja, P.; Langseth, C. M.; Castelo-Branco, G. Cellular architecture of evolving neuroinflammatory lesions and multiple sclerosis pathology. *Cell* **2024**, *187* (8), 1990–2009. DOI: 10.1016/j.cell.2024.02.030."),
    ] {
        assert_eq!(export::citation(&p, style), want, "{}", style.name());
    }
    // every style has a key that maps back to it
    for s in CitationStyle::ALL {
        assert_eq!(CitationStyle::from_key(s.key()), Some(s));
    }
}

#[test]
fn search_by_identifier() {
    let root = tmp().join("lib");
    let lib = open(&root, "mac");
    let a = lib
        .add_paper(
            PaperMeta { doi: "10.1038/NMETH.2563".into(), pmid: "23793237".into(), pmcid: "PMC3880121".into(), ..sample() },
            None,
            None,
            None,
        )
        .unwrap();
    let b = lib
        .add_paper(
            PaperMeta {
                title: "Attention is all you need".into(),
                doi: "10.48550/arXiv.1706.03762".into(),
                arxiv: "1706.03762v7".into(),
                ..sample()
            },
            None,
            None,
            Some("Earlier work (Ke et al., doi:10.1038/nmeth.2563) mapped sequences in situ.".into()),
        )
        .unwrap();
    let first = |q: &str| lib.search(q.into(), 10).unwrap().first().map(|h| h.paper.id.clone());
    for q in [
        "10.1038/nmeth.2563",
        "10.1038/NMETH.2563",
        "doi:10.1038/nmeth.2563",
        "DOI: 10.1038/nmeth.2563",
        "https://doi.org/10.1038/nmeth.2563",
        "https://dx.doi.org/10.1038/nmeth.2563.",
        "(10.1038/nmeth.2563),",
        "23793237",
        "pmid:23793237",
        "https://pubmed.ncbi.nlm.nih.gov/23793237/",
        "PMC3880121",
        "pmc3880121",
    ] {
        assert_eq!(first(q), Some(a.id.clone()), "{q}");
    }
    // the paper itself first, then a paper whose full text cites it
    let hits = lib.search("10.1038/nmeth.2563".into(), 10).unwrap();
    assert_eq!(hits.iter().map(|h| h.paper.id.clone()).collect::<Vec<_>>(), vec![a.id.clone(), b.id.clone()]);
    assert!(hits[0].snippet.contains("[10.1038/nmeth.2563]"), "{}", hits[0].snippet);
    for q in ["1706.03762", "arXiv:1706.03762", "https://arxiv.org/abs/1706.03762v5", "10.48550/arxiv.1706.03762"] {
        assert_eq!(first(q), Some(b.id.clone()), "{q}");
    }
    // a DOI among other words: the paper first, the words searched as usual
    let hits = lib.search("attention 10.1038/nmeth.2563".into(), 10).unwrap();
    assert_eq!(hits.iter().map(|h| h.paper.id.clone()).collect::<Vec<_>>(), vec![a.id.clone(), b.id.clone()]);
    // an unknown DOI with other words leaves the words' search alone
    assert_eq!(first("attention 10.9999/nothing"), Some(b.id.clone()));
    assert!(lib.search("10.9999/nothing".into(), 10).unwrap().is_empty());
    // a number that is no PubMed ID is searched as text
    assert!(lib.search("99999999".into(), 10).unwrap().is_empty());
}

#[test]
fn query_and_doi_parsing() {
    assert_eq!(index::fts_query("spatial omics"), "\"spatial\"* AND \"omics\"*");
    assert_eq!(index::fts_query("\"cell niches\" moscot"), "\"cell niches\" AND \"moscot\"*");
    assert_eq!(index::fts_query("10.1038/nmeth.2563, Hebb's (x)"), "\"10.1038/nmeth.2563\"* AND \"Hebb's\"* AND \"x\"");
    assert_eq!(metadata::doi_in("https://doi.org/10.1038/s41588-024-01664-3").unwrap(), "10.1038/s41588-024-01664-3");
    assert_eq!(metadata::doi_in("see doi:10.1016/j.cell.2024.02.030.").unwrap(), "10.1016/j.cell.2024.02.030");
}

#[test]
#[ignore] // network: cargo test -- --ignored
fn resolves_metadata_online() {
    let m = metadata::resolve("https://doi.org/10.1016/j.cell.2024.02.030").unwrap();
    assert!(m.title.starts_with("Cellular architecture"));
    assert_eq!(m.authors.len(), 14);
    assert_eq!(m.pmid, "38513664");
    let a = metadata::resolve("arXiv:1706.03762").unwrap();
    assert_eq!(a.title, "Attention Is All You Need");
    let p = metadata::resolve("PMC10937399").unwrap();
    assert!(p.title.starts_with("BANKSY"));
}

const BIB: &str = r#"
@string{cell = "Cell"}
@article{Kukanja2024,
  author = {Kukanja, Petra and Langseth, Christoffer M. and Rubio Rodr{\'\i}guez-Kirby, Leslie A. and Castelo-Branco, Gon{\c c}alo},
  title = {{Cellular architecture of evolving neuroinflammatory lesions and multiple sclerosis pathology}},
  journal = cell,
  year = 2024,
  month = apr,
  volume = {187},
  number = {8},
  pages = {1990--2009},
  doi = {10.1016/j.cell.2024.02.030},
  file = {Full Text PDF:/tmp/lunta-import-test/kukanja.pdf:application/pdf},
  keywords = {multiple sclerosis, spatial transcriptomics},
  mendeley-tags = {MS,ISS}
}
@comment{ignored}
@inproceedings{vaswani,
  title="Attention is All you {N}eed",
  author="Vaswani, Ashish and Shazeer, Noam and others",
  booktitle = "Advances in Neural Information Processing Systems",
  year = "2017",
  eprint = {1706.03762}, archivePrefix = {arXiv}
}
"#;

const RIS: &str = "TY  - JOUR\r\nAU  - Lopez, Romain\r\nAU  - Yosef, Nir\r\nTI  - Deep generative modeling for single-cell transcriptomics\r\nJO  - Nature Methods\r\nPY  - 2018/12/01\r\nVL  - 15\r\nSP  - 1053\r\nEP  - 1058\r\nDO  - 10.1038/s41592-018-0229-2\r\nAB  - Single-cell transcriptome measurements can reveal\r\n  unexplored biological diversity.\r\nKW  - scVI\r\nER  - \r\n";

#[test]
fn parses_bibtex_exports() {
    let e = import::parse_bibtex(BIB);
    assert_eq!(e.len(), 2);
    let k = &e[0];
    assert_eq!(k.meta.title, "Cellular architecture of evolving neuroinflammatory lesions and multiple sclerosis pathology");
    assert_eq!(k.meta.authors, vec!["Petra Kukanja", "Christoffer M. Langseth", "Leslie A. Rubio Rodríguez-Kirby", "Gonçalo Castelo-Branco"]);
    assert_eq!(k.meta.journal, "Cell");
    assert_eq!(k.meta.date, "2024-04");
    assert_eq!(k.meta.pages, "1990-2009");
    assert_eq!(k.meta.doi, "10.1016/j.cell.2024.02.030");
    assert_eq!(k.files, vec!["/tmp/lunta-import-test/kukanja.pdf"]);
    assert_eq!(k.tags, vec!["MS", "ISS"]);
    assert_eq!(k.meta.keywords.len(), 2);
    let v = &e[1];
    assert_eq!(v.meta.title, "Attention is All you Need");
    assert_eq!(v.meta.authors, vec!["Ashish Vaswani", "Noam Shazeer"]);
    assert_eq!(v.meta.arxiv, "1706.03762");
    assert_eq!(v.meta.journal, "Advances in Neural Information Processing Systems");
}

#[test]
fn parses_ris_exports() {
    let e = import::parse_any(RIS);
    assert_eq!(e.len(), 1);
    let m = &e[0].meta;
    assert_eq!(m.authors, vec!["Romain Lopez", "Nir Yosef"]);
    assert_eq!(m.date, "2018-12-01");
    assert_eq!(m.pages, "1053-1058");
    assert_eq!(m.abstract_text, "Single-cell transcriptome measurements can reveal unexplored biological diversity.");
    assert_eq!(m.doi, "10.1038/s41592-018-0229-2");
}

#[test]
fn zotero_keywords_are_imported_as_tags() {
    // Zotero's own BibTeX: a tab before each field, its tags in keywords
    let zotero = "@article{smith_spatial_2020,\n\ttitle = {Spatial maps},\n\tdoi = {10.1000/z1},\n\tkeywords = {to read, Methods; spatial},\n}\n";
    assert!(import::zotero_bibtex(zotero));
    let e = &import::parse_bibtex(zotero)[0];
    assert_eq!(e.tags, vec!["to read", "Methods", "spatial"]);
    assert_eq!(e.meta.keywords, vec!["to read", "Methods", "spatial"]);
    // Better BibTeX's layout, known by its attachment in Zotero's storage
    let bbt = "@article{smithSpatial2020,\n  title = {Spatial maps},\n  keywords = {thesis},\n  file = {/Users/me/Zotero/storage/AB12CD/x.pdf}\n}\n";
    assert_eq!(import::parse_bibtex(bbt)[0].tags, vec!["thesis"]);
    // a journal's .bib: keywords are the authors', not tags
    let journal = "@article{Smith2020,\n  title = {Spatial maps},\n  keywords = {spatial transcriptomics, brain},\n}\n";
    assert!(!import::zotero_bibtex(journal));
    let e = &import::parse_bibtex(journal)[0];
    assert!(e.tags.is_empty());
    assert_eq!(e.meta.keywords.len(), 2);
    // Mendeley's keywords are the authors' too: its tags are in mendeley-tags (BIB has a Zotero
    // style file field as well)
    assert_eq!(import::parse_bibtex(BIB)[0].tags, vec!["MS", "ISS"]);
    // a tag already there in another case isn't added twice
    let both = "@article{a,\n\ttitle = {T},\n\ttags = {Methods},\n\tkeywords = {methods, x},\n}\n";
    assert_eq!(import::parse_bibtex(both)[0].tags, vec!["Methods", "x"]);

    // Zotero's RIS: KW lines are its tags; known by its attachments or access dates with the time
    let ris = "TY  - JOUR\r\nTI  - Spatial maps\r\nKW  - to read\r\nKW  - Methods\r\nL1  - files/12/Smith 2020.pdf\r\nER  - \r\n";
    assert!(import::zotero_ris(ris));
    let e = &import::parse_any(ris)[0];
    assert_eq!(e.tags, vec!["to read", "Methods"]);
    assert_eq!(e.meta.keywords, vec!["to read", "Methods"]);
    let accessed = "TY  - ELEC\nTI  - A page\nY2  - 2024/05/12/14:22:01\nKW  - web\nER  - \n";
    assert_eq!(import::parse_any(accessed)[0].tags, vec!["web"]);
    // PubMed's or a journal's RIS: keywords only
    assert!(import::parse_any(RIS)[0].tags.is_empty());
    assert_eq!(import::parse_any(RIS)[0].meta.keywords, vec!["scVI"]);
}

#[test]
fn exports_keep_tags_private() {
    let mut p = keyed_paper(PaperMeta { title: "Spatial maps".into(), keywords: vec!["spatial".into(), "brain".into()], ..Default::default() }, "s");
    p.tags = vec!["to read".into(), "weak methods".into()];
    let bib = export::bibtex(&[p.clone()]);
    assert!(bib.contains("  keywords = {spatial, brain},\n"), "{bib}");
    assert!(!bib.contains("weak methods") && !bib.contains("to read"), "{bib}");
    let ris = export::ris(&[p.clone()]);
    assert_eq!(ris.matches("KW  - ").count(), 2);
    assert!(!ris.contains("weak methods"), "{ris}");
    // the keywords of a paper's own .bib are kept
    let own = std::collections::BTreeMap::from([("s".to_string(), vec![("keywords".to_string(), "mine, brain".to_string())])]);
    let bib = export::bibtex_with(&[p.clone()], export::BibtexOptions::default(), &own);
    assert!(bib.contains("  keywords = {mine, brain, spatial},\n"), "{bib}");
    assert_eq!(bib.matches("keywords = ").count(), 1);
    // no keywords: no field, whatever the tags
    let mut bare = keyed_paper(PaperMeta { title: "Bare".into(), ..Default::default() }, "b");
    bare.tags = vec!["mine".into()];
    assert!(!export::bibtex(&[bare.clone()]).contains("keywords"));
    assert!(!export::ris(&[bare]).contains("KW  -"));
}

#[test]
fn the_same_paper_by_another_id_is_not_added_twice() {
    let lib = open(&tmp().join("lib"), "mac");
    let add = |m: PaperMeta| lib.add_paper(m, None, None, None).unwrap().id;
    // a preprint's DOI as a link names a version: the same paper
    let pre = add(PaperMeta { title: "Spatial cell type mapping".into(), doi: "10.1101/2021.06.04.447052".into(), work_type: "posted-content".into(), ..Default::default() });
    assert_eq!(add(PaperMeta { title: "Spatial cell type mapping".into(), doi: "https://www.biorxiv.org/content/10.1101/2021.06.04.447052v2".into(), ..Default::default() }), pre);
    // an arXiv paper added with the journal's DOI (as arXiv's details gave it), then by its arXiv id
    let graphene = add(PaperMeta { title: "Electric Field Effect in Atomically Thin Carbon Films".into(), doi: "10.1126/science.1102896".into(), arxiv: "cond-mat/0410550".into(), journal: "arXiv".into(), ..Default::default() });
    assert_eq!(add(PaperMeta { title: "Electric Field Effect in Atomically Thin Carbon Films".into(), doi: "10.48550/arXiv.cond-mat/0410550".into(), arxiv: "cond-mat/0410550".into(), ..Default::default() }), graphene);
    // a paper added by its PubMed ID without a DOI, then by its DOI
    let pm = add(PaperMeta { title: "A hexagonal planar transition-metal complex".into(), pmid: "31597960".into(), ..Default::default() });
    assert_eq!(add(PaperMeta { title: "A hexagonal planar transition-metal complex".into(), doi: "10.1038/s41586-019-1616-2".into(), pmid: "31597960".into(), ..Default::default() }), pm);
    assert_eq!(lib.paper(pm).unwrap().meta.doi, "10.1038/s41586-019-1616-2");
    // two papers with DOIs of their own stay two, whatever else they share
    let a = add(PaperMeta { title: "A".into(), doi: "10.1000/a1".into(), pmid: "1".into(), ..Default::default() });
    assert_ne!(add(PaperMeta { title: "B".into(), doi: "10.1000/b1".into(), pmid: "1".into(), ..Default::default() }), a);
}

#[test]
fn import_merges_duplicates_and_copies_pdfs() {
    std::fs::create_dir_all("/tmp/lunta-import-test").unwrap();
    std::fs::write("/tmp/lunta-import-test/kukanja.pdf", b"%PDF-1.7 test").unwrap();
    let root = tmp().join("lib");
    let lib = open(&root, "mac");
    lib.add_paper(sample(), None, None, None).unwrap(); // already in the library, without PDF
    let mut entries = import::parse_bibtex(BIB);
    entries.extend(import::parse_any(RIS));
    entries.push(import::ImportEntry::default()); // empty → skipped
    let r = lib.import_entries(entries).unwrap();
    assert_eq!((r.added, r.merged, r.skipped, r.pdfs_copied), (2, 1, 1, 1));
    let k = lib.find_by_doi("10.1016/j.cell.2024.02.030".into()).unwrap();
    assert!(k.has_pdf);
    assert_eq!(k.tags, vec!["ISS".to_string(), "MS".to_string()]);
    // importing again changes nothing
    let r2 = lib.import_entries(import::parse_bibtex(BIB)).unwrap();
    assert_eq!((r2.added, r2.merged), (0, 2));
    assert_eq!(lib.full_papers(PaperFilter::default(), SortKey::Added).len(), 3);
}

#[test]
fn import_keeps_notes_as_paper_notes_once() {
    let lib = open(&tmp().join("lib"), "mac");
    let bib = "@article{a, title={Spatial transcriptomics of the mouse brain}, doi={10.1000/notes1}, annote={Read for the methods}}\n";
    let ris = "TY  - JOUR\nTI  - Single-cell variational inference of gene expression\nDO  - 10.1000/notes2\nN1  - Compare with scVI\nER  - \n";
    let notes = |doi: &str| {
        let p = lib.find_by_doi(doi.into()).unwrap();
        lib.annotations(p.id).into_iter().filter(|a| a.quote.is_empty()).map(|a| a.note).collect::<Vec<_>>()
    };
    let mut entries = import::parse_bibtex(bib);
    entries.extend(import::parse_any(ris));
    lib.import_entries(entries).unwrap();
    assert_eq!(notes("10.1000/notes1"), vec!["Read for the methods"]);
    assert_eq!(notes("10.1000/notes2"), vec!["Compare with scVI"]);
    let a = &lib.annotations(lib.find_by_doi("10.1000/notes1".into()).unwrap().id)[0];
    assert_eq!((a.kind.clone(), a.location.as_str()), (AnnotationKind::Note, "paper"));
    // importing the same file again doesn't add the note twice
    lib.import_entries(import::parse_bibtex(bib)).unwrap();
    lib.import_entries(import::parse_any(ris)).unwrap();
    assert_eq!(notes("10.1000/notes1").len(), 1);
    assert_eq!(notes("10.1000/notes2").len(), 1);
}

#[test]
fn adding_a_paper_again_keeps_its_pdf() {
    let lib = open(&tmp().join("lib"), "mac");
    let m = || PaperMeta { title: "Spatial transcriptomics of the mouse brain".into(), doi: "10.1000/keep".into(), ..Default::default() };
    let pdf = |id: &str| std::fs::read(lib.file_path(id.into(), FileKind::Pdf).unwrap()).unwrap();
    let p = lib.add_paper(m(), Some(b"%PDF-1.7 first".to_vec()), None, None).unwrap();
    // added again with another PDF (by its DOI, as Add PDF does, or by the details)
    assert!(!lib.attach_pdf_if_missing(p.id.clone(), b"%PDF-1.7 second".to_vec()).unwrap());
    assert_eq!(lib.add_paper(m(), Some(b"%PDF-1.7 third".to_vec()), None, None).unwrap().id, p.id);
    assert_eq!(pdf(&p.id), b"%PDF-1.7 first");
    // a paper without a PDF (or whose file is gone) gets it
    let q = lib.add_paper(PaperMeta { title: "Another paper".into(), doi: "10.1000/nopdf".into(), ..Default::default() }, None, None, None).unwrap();
    assert!(lib.attach_pdf_if_missing(q.id.clone(), b"%PDF-1.7 given".to_vec()).unwrap());
    assert_eq!(pdf(&q.id), b"%PDF-1.7 given");
    std::fs::remove_file(lib.file_path(q.id.clone(), FileKind::Pdf).unwrap()).unwrap();
    lib.add_paper(PaperMeta { title: "Another paper".into(), doi: "10.1000/nopdf".into(), ..Default::default() }, Some(b"%PDF-1.7 again".to_vec()), None, None).unwrap();
    assert_eq!(pdf(&q.id), b"%PDF-1.7 again");
}

#[test]
fn import_does_not_merge_papers_whose_identifiers_differ() {
    let lib = open(&tmp().join("lib"), "mac");
    let entry = |title: &str, m: PaperMeta| import::ImportEntry { meta: PaperMeta { title: title.into(), ..m }, ..Default::default() };
    // a paper in the library, and an entry with its title but another DOI (its erratum), PubMed
    // ID or arXiv id: two works
    let cases = [
        (PaperMeta { doi: "10.1000/original".into(), ..Default::default() }, PaperMeta { doi: "10.1000/erratum".into(), ..Default::default() }),
        (PaperMeta { pmid: "111".into(), ..Default::default() }, PaperMeta { pmid: "222".into(), ..Default::default() }),
        (PaperMeta { arxiv: "2101.00001".into(), ..Default::default() }, PaperMeta { arxiv: "2101.00002v1".into(), ..Default::default() }),
    ];
    for (i, (have, other)) in cases.into_iter().enumerate() {
        let title = format!("Spatial transcriptomics of the mouse brain, part {i}");
        lib.add_paper(PaperMeta { title: title.clone(), ..have.clone() }, None, None, None).unwrap();
        let r = lib.import_entries(vec![entry(&title, other)]).unwrap();
        assert_eq!((r.added, r.merged), (1, 0), "{title}");
    }
    // the same identifier (another arXiv version) still merges by title
    let r = lib.import_entries(vec![
        entry("Spatial transcriptomics of the mouse brain, part 2", PaperMeta { arxiv: "arXiv:2101.00001v2".into(), journal: "J".into(), ..Default::default() }),
        entry("Spatial transcriptomics of the mouse brain, part 1", PaperMeta { pmid: "111".into(), ..Default::default() }),
    ]).unwrap();
    assert_eq!((r.added, r.merged), (0, 2));
    assert_eq!(lib.full_papers(PaperFilter::default(), SortKey::Added).len(), 6);
}

#[test]
fn opens_epub_for_reading() {
    // an EPUB made by the converter: LUNTA_TEST_EPUB=/path/to/attention-is-all-you-need.epub cargo test
    let Ok(path) = std::env::var("LUNTA_TEST_EPUB") else { return };
    let src = std::path::Path::new(&path);
    let root = tmp().join("lib");
    let lib = open(&root, "mac");
    let p = lib.add_paper(PaperMeta { title: "Attention".into(), ..Default::default() }, None, Some(std::fs::read(src).unwrap()), None).unwrap();
    let book = lib.open_epub(p.id.clone()).unwrap();
    assert!(book.chapters.len() > 3, "{:?}", book.chapters.len());
    assert!(book.chapters.iter().all(|c| std::path::Path::new(&c.path).exists()));
    assert!(book.toc.iter().any(|t| t.title.contains("Model Architecture")), "{:?}", book.toc.iter().map(|t| &t.title).collect::<Vec<_>>());
    let all = std::fs::read_to_string(&book.combined).unwrap();
    assert!(all.contains("id=\"section-1\"") && all.contains("Model Architecture"));
    assert!(!all.contains("href=\"ch0"), "links between sections should be in-page");
    // second open reuses the unpacked copy
    assert_eq!(lib.open_epub(p.id).unwrap().dir, book.dir);
}

#[test]
#[ignore] // network
fn finds_open_access_pdfs() {
    let m = metadata::resolve("10.1016/j.cell.2024.02.030").unwrap();
    let c = metadata::pdf_candidates(&m);
    println!("{c:#?}");
    // a published (Cell) paper never gets its bioRxiv preprint
    assert!(!c.iter().any(|x| x.url.contains("biorxiv") || x.version == "preprint"), "no preprints for a published paper");
    assert!(metadata::is_preprint_doi("10.1101/2024.01.02.573123") && !metadata::is_preprint_doi("10.1016/j.cell.2024.02.030"));
    // a preprint itself still finds its own PDF
    let pre = metadata::resolve("10.1101/2023.04.13.536804").unwrap();
    assert!(metadata::pdf_candidates(&pre).iter().any(|x| x.version == "preprint" || x.url.contains("rxiv")), "{:#?}", metadata::pdf_candidates(&pre));
    let banksy = metadata::resolve("PMC10937399").unwrap();
    let c2 = metadata::pdf_candidates(&banksy);
    assert_eq!(c2[0].label, "PubMed Central");
    let pdf = metadata::download_pdf(&c2[0].url).unwrap();
    assert!(pdf.len() > 100_000);
}

fn cand(url: &str, version: &str) -> metadata::PdfCandidate {
    metadata::PdfCandidate { url: url.into(), label: url.into(), version: version.into() }
}

/// A stand-in download: (url, delay, gives a PDF?). Records which were started.
fn fake_fetch(
    plan: Vec<(&'static str, u64, bool)>,
    started: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
) -> metadata::RaceFetch {
    std::sync::Arc::new(move |c: &metadata::PdfCandidate, sig: &metadata::RaceSignal| {
        started.lock().unwrap().push(c.url.clone());
        let (_, ms, ok) = *plan.iter().find(|p| p.0 == c.url).unwrap();
        let t = std::time::Instant::now();
        while t.elapsed() < std::time::Duration::from_millis(ms) {
            if sig.cancel.load(std::sync::atomic::Ordering::Relaxed) {
                return Err(CoreError::Network("cancelled".into()));
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        if ok { Ok(format!("%PDF {}", c.url).into_bytes()) } else { Err(CoreError::Network("not a PDF".into())) }
    })
}

#[test]
fn pdf_race_takes_the_first_real_pdf_without_waiting_for_a_dead_source() {
    use std::time::{Duration, Instant};
    let started = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
    // the best source hangs (a server that doesn't answer), the second is quick
    let cands = vec![cand("a", "published"), cand("b", "published"), cand("c", "published")];
    let f = fake_fetch(vec![("a", 5000, true), ("b", 50, true), ("c", 50, true)], started.clone());
    let t = Instant::now();
    let (c, d) = metadata::race_pdfs(&cands, Duration::from_millis(100), f).unwrap();
    assert_eq!(c.url, "b");
    assert!(d.starts_with(b"%PDF"));
    assert!(t.elapsed() < Duration::from_millis(1000), "{:?}", t.elapsed());
    // "c" never needed
    assert_eq!(*started.lock().unwrap(), vec!["a", "b"]);
}

#[test]
fn pdf_race_moves_on_at_once_when_a_source_fails() {
    use std::time::{Duration, Instant};
    let started = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
    let cands = vec![cand("a", "published"), cand("b", "published")];
    let f = fake_fetch(vec![("a", 10, false), ("b", 10, true)], started.clone());
    let t = Instant::now();
    // a long stagger: the failure itself starts the next one
    let (c, _) = metadata::race_pdfs(&cands, Duration::from_secs(5), f).unwrap();
    assert_eq!(c.url, "b");
    assert!(t.elapsed() < Duration::from_secs(1));
}

#[test]
fn pdf_race_keeps_the_best_version_when_it_downloads() {
    use std::time::Duration;
    let started = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
    // the published PDF is slow (but comes); a quick accepted manuscript and preprint aren't
    // raced against it: a worse version is only tried when no better one gave a PDF
    let cands = vec![cand("pub", "published"), cand("acc", "accepted"), cand("pre", "preprint")];
    let f = fake_fetch(vec![("pub", 400, true), ("acc", 10, true), ("pre", 10, true)], started.clone());
    let (c, _) = metadata::race_pdfs(&cands, Duration::from_millis(50), f).unwrap();
    assert_eq!(c.url, "pub");
    assert_eq!(*started.lock().unwrap(), vec!["pub"]);
    // the published ones all fail: the accepted manuscript
    let started = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
    let f = fake_fetch(vec![("pub", 10, false), ("acc", 10, true), ("pre", 10, true)], started.clone());
    let (c, _) = metadata::race_pdfs(&cands, Duration::from_millis(50), f).unwrap();
    assert_eq!(c.url, "acc");
    // none at all
    let f = fake_fetch(vec![("pub", 10, false), ("acc", 10, false), ("pre", 10, false)], std::sync::Arc::new(std::sync::Mutex::new(vec![])));
    assert!(metadata::race_pdfs(&cands, Duration::from_millis(50), f).is_none());
}

#[test]
fn pdf_race_stops_the_losers() {
    use std::time::{Duration, Instant};
    let cancelled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let seen = cancelled.clone();
    let f: metadata::RaceFetch = std::sync::Arc::new(move |c: &metadata::PdfCandidate, sig: &metadata::RaceSignal| {
        if c.url == "fast" {
            std::thread::sleep(Duration::from_millis(30));
            return Ok(b"%PDF".to_vec());
        }
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(5) {
            if sig.cancel.load(std::sync::atomic::Ordering::Relaxed) {
                seen.store(true, std::sync::atomic::Ordering::Relaxed);
                return Err(CoreError::Network("cancelled".into()));
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(b"%PDF".to_vec())
    });
    let cands = vec![cand("slow", "published"), cand("fast", "published")];
    let (c, _) = metadata::race_pdfs(&cands, Duration::from_millis(20), f).unwrap();
    assert_eq!(c.url, "fast");
    let t = Instant::now();
    while !cancelled.load(std::sync::atomic::Ordering::Relaxed) && t.elapsed() < Duration::from_secs(2) {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(cancelled.load(std::sync::atomic::Ordering::Relaxed), "the slow download was told to stop");
}

#[test]
fn pdf_candidates_asks_the_sources_at_once() {
    use std::time::{Duration, Instant};
    // each source answers after 300 ms: one after the other took 900 ms
    let get: metadata::Get = std::sync::Arc::new(|url: &str| -> Result<String> {
        std::thread::sleep(Duration::from_millis(300));
        if url.contains("europepmc") {
            // Europe PMC knows nothing (it has bad minutes): the PMCID comes from OpenAlex
            Ok(r#"{"resultList":{"result":[]}}"#.into())
        } else if url.contains("openalex") {
            Ok(r#"{"ids":{"pmcid":"https://www.ncbi.nlm.nih.gov/pmc/articles/7056644"},
                   "locations":[{"pdf_url":"https://x.org/p.pdf","version":"publishedVersion","source":{"display_name":"X"}},
                                {"pdf_url":"https://y.org/a.pdf","version":"acceptedVersion","source":{"display_name":"Y"}}]}"#.into())
        } else if url.contains("pmc-oa-opendata") {
            Ok("<Key>PMC7056644.1/PMC7056644.1.pdf</Key><Key>PMC7056644.2/PMC7056644.2.pdf</Key>".into())
        } else {
            Err(CoreError::Network("unexpected".into()))
        }
    });
    let m = PaperMeta { doi: "10.1038/s41592-019-0686-2".into(), ..Default::default() };
    let t = Instant::now();
    let c = metadata::pdf_candidates_with(&m, get.clone());
    // Europe PMC and OpenAlex together, then the archive
    assert!(t.elapsed() < Duration::from_millis(800), "{:?}", t.elapsed());
    let urls: Vec<&str> = c.iter().map(|x| x.url.as_str()).collect();
    assert_eq!(urls, vec!["https://pmc-oa-opendata.s3.amazonaws.com/PMC7056644.2/PMC7056644.2.pdf", "https://x.org/p.pdf", "https://y.org/a.pdf"]);
    assert_eq!(c[0].label, "PubMed Central");
    assert_eq!(c[2].version, "accepted");
    // with the PMCID known, the archive is asked at the same time as the others
    let m = PaperMeta { doi: "10.1038/s41592-019-0686-2".into(), pmcid: "PMC7056644".into(), ..Default::default() };
    let t = Instant::now();
    let c = metadata::pdf_candidates_with(&m, get.clone());
    assert!(t.elapsed() < Duration::from_millis(550), "{:?}", t.elapsed());
    assert_eq!(c[0].label, "PubMed Central");
}

#[test]
fn pdf_candidates_dont_wait_long_for_a_hanging_source() {
    use std::time::{Duration, Instant};
    // Europe PMC hangs (it has bad minutes); OpenAlex answers: 1.5 s more for Europe PMC, not 8
    let get: metadata::Get = std::sync::Arc::new(|url: &str| -> Result<String> {
        if url.contains("europepmc") {
            std::thread::sleep(Duration::from_secs(20));
            Err(CoreError::Network("timeout".into()))
        } else if url.contains("openalex") {
            std::thread::sleep(Duration::from_millis(100));
            Ok(r#"{"locations":[{"pdf_url":"https://x.org/p.pdf","version":"publishedVersion"}]}"#.into())
        } else {
            Err(CoreError::Network("unexpected".into()))
        }
    });
    let m = PaperMeta { doi: "10.1/x".into(), ..Default::default() };
    let t = Instant::now();
    let c = metadata::pdf_candidates_with(&m, get);
    assert!(t.elapsed() < Duration::from_millis(2500), "{:?}", t.elapsed());
    assert_eq!(c.len(), 1);
    assert_eq!(c[0].label, "open-access copy");
}

/// Europe PMC's answer for 10.1073/pnas.0701466104 (PNAS 2007, PMC1937554; recorded 1 Dec 2026,
/// trimmed): free to read in Europe PMC / PMC (html and pdf "F"), not in the open-access subset.
const EPMC_PNAS_2007: &str = r#"{"resultList":{"result":[{"pmcid":"PMC1937554","pmid":"17646651","doi":"10.1073/pnas.0701466104",
  "isOpenAccess":"N","inEPMC":"Y","inPMC":"Y","hasPDF":"Y",
  "fullTextUrlList":{"fullTextUrl":[
    {"availability":"Subscription required","availabilityCode":"S","documentStyle":"doi","site":"DOI","url":"https://doi.org/10.1073/pnas.0701466104"},
    {"availability":"Free","availabilityCode":"F","documentStyle":"html","site":"Europe_PMC","url":"https://europepmc.org/articles/PMC1937554"},
    {"availability":"Free","availabilityCode":"F","documentStyle":"pdf","site":"Europe_PMC","url":"https://europepmc.org/articles/PMC1937554?pdf=render"},
    {"availability":"Free","availabilityCode":"F","documentStyle":"doi","site":"DOI","url":"https://doi.org/10.1073/pnas.0701466104"}]}}]}}"#;

/// OpenAlex's answer for the same paper (recorded, trimmed): open in PMC, no PDF link anywhere.
const OPENALEX_PNAS_2007: &str = r#"{"type":"article","ids":{"pmcid":"https://www.ncbi.nlm.nih.gov/pmc/articles/1937554"},
  "open_access":{"is_oa":true,"oa_status":"green","oa_url":"https://pmc.ncbi.nlm.nih.gov/articles/PMC1937554/"},
  "best_oa_location":{"is_oa":true,"landing_page_url":"https://pmc.ncbi.nlm.nih.gov/articles/PMC1937554/","pdf_url":null,
    "source":{"display_name":"PubMed Central"},"version":"publishedVersion"},
  "locations":[
    {"is_oa":false,"landing_page_url":"https://doi.org/10.1073/pnas.0701466104","pdf_url":null,
     "source":{"display_name":"Proceedings of the National Academy of Sciences"},"version":"publishedVersion"},
    {"is_oa":true,"landing_page_url":"https://pmc.ncbi.nlm.nih.gov/articles/PMC1937554/","pdf_url":null,
     "source":{"display_name":"PubMed Central"},"version":"publishedVersion"}]}"#;

/// PMC's answer to an app asking for the PDF: a browser check (proof of work), not the PDF.
const PMC_CHALLENGE: &str = "<!DOCTYPE html><html><head><title>Preparing to download ...</title></head><body><script>/* proof of work */</script></body></html>";

/// The network for the PNAS 2007 paper: the lookups, and downloads that Europe PMC refuses
/// (403) and PMC answers with its browser check. `pdf_from`: a candidate that does download.
fn pnas_2007_net(epmc: &'static str, oa: &'static str, pdf_from: Option<&'static str>) -> (metadata::Get, metadata::RaceFetch) {
    let get: metadata::Get = std::sync::Arc::new(move |url: &str| -> Result<String> {
        if url.contains("europepmc") {
            Ok(epmc.into())
        } else if url.contains("openalex") {
            Ok(oa.into())
        } else if url.contains("pmc-oa-opendata") {
            // not in the open-access subset: the archive has nothing
            Ok("<ListBucketResult><KeyCount>0</KeyCount></ListBucketResult>".into())
        } else {
            Err(CoreError::Network("unexpected".into()))
        }
    });
    let fetch: metadata::RaceFetch = std::sync::Arc::new(move |c: &metadata::PdfCandidate, _sig: &metadata::RaceSignal| {
        if pdf_from.is_some_and(|u| c.url == u) {
            return metadata::as_pdf(b"%PDF-1.4 the paper".to_vec());
        }
        if c.url.contains("europepmc.org") {
            return Err(CoreError::Network("http status: 403".into()));
        }
        metadata::as_pdf(PMC_CHALLENGE.as_bytes().to_vec())
    });
    (get, fetch)
}

#[test]
fn find_pdf_says_where_a_paper_is_free_to_read_when_the_site_refuses_apps_its_pdf() {
    use std::time::Duration;
    let m = PaperMeta { doi: "10.1073/pnas.0701466104".into(), journal: "Proceedings of the National Academy of Sciences".into(), ..Default::default() };
    let (get, fetch) = pnas_2007_net(EPMC_PNAS_2007, OPENALEX_PNAS_2007, None);
    let (cands, _) = metadata::pdf_sources_with(&m, get.clone());
    assert_eq!(cands.iter().map(|c| c.url.as_str()).collect::<Vec<_>>(), vec!["https://europepmc.org/articles/PMC1937554?pdf=render"]);
    let found = metadata::search_pdf_with(&m, get.clone(), Duration::from_millis(20), fetch.clone());
    assert!(found.pdf.is_none());
    assert_eq!(found.readable.as_ref().unwrap().note, "Free to read on PubMed Central, but PubMed Central doesn’t let apps download its PDFs.");
    assert_eq!(
        found.readable,
        Some(metadata::readable_at_page("https://pmc.ncbi.nlm.nih.gov/articles/PMC1937554/", "PubMed Central"))
    );
    // PMC's browser check is not taken for a PDF
    assert!(metadata::as_pdf(PMC_CHALLENGE.as_bytes().to_vec()).is_err());

    // in the library: nothing attached, the page to open
    let lib = open(&tmp().join("lib"), "mac");
    let p = lib.add_paper(m.clone(), None, None, None).unwrap();
    let o = lib.find_pdf_outcome(p.id.clone(), |m| metadata::search_pdf_with(m, get.clone(), Duration::from_millis(20), fetch.clone())).unwrap();
    assert_eq!(o.source, None);
    assert_eq!(o.readable_at.as_ref().map(|r| r.label.as_str()), Some("PubMed Central"));
    assert_eq!(lib.file_status(p.id.clone(), FileKind::Pdf), FileStatus::Missing);

    // a PDF that does download wins, and nothing is said about pages
    let (get, fetch) = pnas_2007_net(EPMC_PNAS_2007, OPENALEX_PNAS_2007, Some("https://europepmc.org/articles/PMC1937554?pdf=render"));
    let o = lib.find_pdf_outcome(p.id.clone(), |m| metadata::search_pdf_with(m, get.clone(), Duration::from_millis(20), fetch.clone())).unwrap();
    assert_eq!(o, metadata::FindPdfOutcome { source: Some("Europe PMC".into()), readable_at: None });
    assert_eq!(lib.file_status(p.id.clone(), FileKind::Pdf), FileStatus::Local);
}

#[test]
fn find_pdf_free_to_read_from_one_source_alone() {
    use std::time::Duration;
    let m = PaperMeta { doi: "10.1073/pnas.0701466104".into(), ..Default::default() };
    let run = |epmc: &'static str, oa: &'static str| {
        let (get, fetch) = pnas_2007_net(epmc, oa, None);
        metadata::search_pdf_with(&m, get, Duration::from_millis(20), fetch).readable
    };
    let pmc = Some(metadata::readable_at_page("https://pmc.ncbi.nlm.nih.gov/articles/PMC1937554/", "PubMed Central"));
    // Europe PMC alone (OpenAlex had bad minutes)
    assert_eq!(run(EPMC_PNAS_2007, "{}"), pmc);
    // OpenAlex alone (Europe PMC knows nothing)
    assert_eq!(run(r#"{"resultList":{"result":[]}}"#, OPENALEX_PNAS_2007), pmc);
    // subscription only, nowhere open: nothing to point to
    let closed = r#"{"resultList":{"result":[{"fullTextUrlList":{"fullTextUrl":[
        {"availabilityCode":"S","documentStyle":"doi","site":"DOI","url":"https://doi.org/10.1/x"}]}}]}}"#;
    let oa_closed = r#"{"open_access":{"is_oa":false},"best_oa_location":null,
        "locations":[{"is_oa":false,"landing_page_url":"https://doi.org/10.1/x","source":{"display_name":"J"}}]}"#;
    assert_eq!(run(closed, oa_closed), None);
    // free at the journal only (Europe PMC "F" at the DOI): the journal's page, by its name
    let at_journal = r#"{"resultList":{"result":[{"fullTextUrlList":{"fullTextUrl":[
        {"availabilityCode":"F","documentStyle":"doi","site":"DOI","url":"https://doi.org/10.1/x"}]}}]}}"#;
    let m2 = PaperMeta { doi: "10.1/x".into(), journal: "J Free".into(), ..Default::default() };
    let (get, fetch) = pnas_2007_net(at_journal, oa_closed, None);
    assert_eq!(
        metadata::search_pdf_with(&m2, get, Duration::from_millis(20), fetch).readable,
        Some(metadata::readable_at_page("https://doi.org/10.1/x", "J Free"))
    );
    // a site not known to refuse apps: only that Lunta couldn't download it
    assert_eq!(metadata::readable_at_page("https://doi.org/10.1/x", "J Free").note, "Free to read on J Free, but Lunta couldn’t download the PDF from there.");
}

/// A bioRxiv preprint without a PDF an app may download: its own page to open, not the journal
/// version OpenAlex lists first (OpenAlex's answer for 10.1101/2025.06.26.661135, shortened).
#[test]
fn find_pdf_points_a_biorxiv_preprint_to_its_page() {
    use std::time::Duration;
    let oa = r#"{"type":"article","ids":{},"best_oa_location":{"is_oa":true,"landing_page_url":"https://doi.org/10.1016/j.cell.2026.07.052","pdf_url":null,"version":"publishedVersion","source":{"display_name":"Cell"}},
        "locations":[{"is_oa":true,"landing_page_url":"https://doi.org/10.1016/j.cell.2026.07.052","pdf_url":null,"version":"publishedVersion","source":{"display_name":"Cell"}},
        {"is_oa":true,"landing_page_url":"https://doi.org/10.1101/2025.06.26.661135","pdf_url":null,"version":"submittedVersion","source":{"display_name":"bioRxiv (Cold Spring Harbor Laboratory)"}}]}"#;
    let none = r#"{"resultList":{"result":[]}}"#;
    let m = PaperMeta { doi: "10.1101/2025.06.26.661135".into(), work_type: "posted-content".into(), ..Default::default() };
    let (get, fetch) = pnas_2007_net(none, oa, None);
    let found = metadata::search_pdf_with(&m, get, Duration::from_millis(20), fetch);
    assert!(found.pdf.is_none());
    let r = found.readable.unwrap();
    assert_eq!((r.url.as_str(), r.label.as_str()), ("https://doi.org/10.1101/2025.06.26.661135", "bioRxiv"));
    assert_eq!(r.note, "Free to read on bioRxiv, but bioRxiv doesn’t let apps download its PDFs.");
    // medRxiv's by its DOI
    let m = PaperMeta { doi: "10.1101/2020.04.14.20062463".into(), ..Default::default() };
    let (get, fetch) = pnas_2007_net(none, "{}", None);
    assert_eq!(metadata::search_pdf_with(&m, get, Duration::from_millis(20), fetch).readable.map(|r| r.label), Some("medRxiv".to_string()));
    // a Cold Spring Harbor journal's DOI isn't a preprint's
    let m = PaperMeta { doi: "10.1101/gr.275224.120".into(), ..Default::default() };
    let (get, fetch) = pnas_2007_net(none, "{}", None);
    assert_eq!(metadata::search_pdf_with(&m, get, Duration::from_millis(20), fetch).readable, None);
}

#[test]
fn icloud_placeholders_count_as_present() {
    let root = tmp().join("lib");
    let lib = open(&root, "phone");
    let p = lib.add_paper(sample(), None, None, None).unwrap();
    let dir = root.join("papers").join(&p.id);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(".book.epub.icloud"), b"").unwrap(); // what iOS shows before download
    lib.reindex().unwrap();
    assert!(lib.paper(p.id.clone()).unwrap().has_epub);
    assert_eq!(lib.file_status(p.id.clone(), FileKind::Epub), FileStatus::InCloud);
    assert_eq!(lib.file_status(p.id.clone(), FileKind::Pdf), FileStatus::Missing);
    assert!(lib.expected_file_path(p.id.clone(), FileKind::Epub).ends_with("book.epub"));
    assert_eq!(lib.pending_downloads().len(), 1);
    lib.attach_file(p.id.clone(), FileKind::AudioIndex, b"{}".to_vec()).unwrap();
    assert!(lib.paper(p.id.clone()).unwrap().has_audio);
}

#[test]
#[ignore] // network (OpenAlex): LUNTA_LIVE_OPENALEX=1 cargo test -- --ignored
fn discovers_papers_on_openalex() {
    let hits = metadata::discover("spatial transcriptomics multiple sclerosis lesions", 10).unwrap();
    assert!(!hits.is_empty());
    assert!(hits.iter().any(|h| !h.meta.abstract_text.is_empty() && !h.meta.authors.is_empty()));
    for h in hits.iter().take(5) { println!("{} | {} | {} | cited {}", h.meta.title, h.meta.journal, h.meta.date, h.cited_by); }
}

#[test]
fn folders_nest_and_refuse_cycles() {
    let root = tmp().join("lib");
    let lib = open(&root, "mac");
    let a = lib.create_collection("Thesis".into(), None).unwrap();
    let b = lib.create_collection("Chapter 1".into(), None).unwrap();
    lib.move_collection(b.id.clone(), Some(a.id.clone())).unwrap();
    let cols = lib.collections();
    assert_eq!(cols.iter().find(|c| c.id == b.id).unwrap().parent.as_deref(), Some(a.id.as_str()));
    assert!(lib.move_collection(a.id.clone(), Some(b.id.clone())).is_err());
    assert!(lib.move_collection(a.id.clone(), Some(a.id.clone())).is_err());
    lib.move_collection(b.id.clone(), None).unwrap();
    assert!(lib.collections().iter().all(|c| c.parent.is_none()));
}

#[test]
#[ignore] // online (OpenAlex): LUNTA_LIVE_OPENALEX=1 cargo test -- --ignored
fn watches_find_recent_papers() {
    use crate::metadata::{journal_name, watch_new, WatchKind};
    let since = "2024-01-01";
    let t = watch_new(WatchKind::Topic, "velocity-based training", since, 5).unwrap();
    assert!(!t.is_empty() && t.iter().all(|h| h.meta.date.as_str() >= since), "{:?}", t.iter().map(|h| &h.meta.date).collect::<Vec<_>>());
    let a = watch_new(WatchKind::Author, "Jonathon Weakley", since, 5).unwrap();
    assert!(!a.is_empty());
    let c = watch_new(WatchKind::Citing, "10.1519/SSC.0000000000000560", "2021-01-01", 5).unwrap();
    assert_eq!(journal_name("nature neuroscience").unwrap().as_deref(), Some("Nature Neuroscience"));
    let n = watch_new(WatchKind::Journal, "Nature Neuroscience", "2025-06-01", 5).unwrap();
    assert!(!n.is_empty() && n.iter().all(|h| h.meta.journal == "Nature Neuroscience"), "{:?}", n.iter().map(|h| &h.meta.journal).collect::<Vec<_>>());
    assert!(!c.is_empty());
    println!("topic {} author {} citing {}", t.len(), a.len(), c.len());
    for h in t.iter().chain(&a).chain(&c) { println!("{} | {}", h.meta.date, h.meta.title); }
}

#[test]
#[ignore] // network: cargo test -- --ignored
fn journal_styles_online() {
    let dir = tmp();
    let cache = dir.to_str().unwrap();
    let p = Paper {
        id: "p1".into(),
        meta: sample(),
        added: 0,
        modified: 0,
        has_pdf: false,
        has_epub: false,
        has_audio: false,
        read: false,
        starred: false,
        must_read: false,
        collections: vec![],
        tags: vec![],
        annotation_count: 0,
        cite_key: String::new(),
        keep_from_ai: false, no_lookups: false,
    };
    let hits = csl::search(cache, "nature neuroscience", 5).unwrap();
    assert_eq!(hits[0].id, "nature-neuroscience", "{hits:?}");
    let mut q = p.clone();
    q.id = "p2".into();
    q.meta.authors = vec!["Ada Lee".into()];
    q.meta.date = "2021".into();
    for style in ["nature-neuroscience", "elife", "cell-reports"] {
        let r = csl::render(cache, style, &[p.clone(), q.clone()], &[vec!["p1".into(), "p2".into()], vec!["p2".into()]]).unwrap();
        println!("{style} [{}]: {:?}", r.style_title, r.citations);
        for e in &r.bibliography { println!("   {}", e.text); }
        assert_eq!(r.citations.len(), 2);
        assert_eq!(r.bibliography.len(), 2);
    }
}

#[test]
fn sorts_by_journal_cite_key_highlights_and_status() {
    let root = tmp();
    let lib = open(&root, "mac");
    let add = |title: &str, journal: &str, doi: &str| {
        let m = PaperMeta { title: title.into(), journal: journal.into(), doi: doi.into(), authors: vec!["A. Author".into()], date: "2020".into(), ..Default::default() };
        lib.add_paper(m, None, None, None).unwrap().id
    };
    let a = add("Beta", "nature", "10.1/a");
    let b = add("Alpha", "Nature", "10.1/b");
    let c = add("Gamma", "", "10.1/c");
    let d = add("Delta", "Cell", "10.1/d");
    let ids = |k: SortKey| lib.papers(PaperFilter::default(), k).into_iter().map(|p| p.id).collect::<Vec<_>>();
    // journals A to Z whatever their case, by title within one, the paper without a journal last
    assert_eq!(ids(SortKey::Journal), vec![d.clone(), b.clone(), a.clone(), c.clone()]);
    // citation keys A to Z
    for (id, key) in [(&a, "zeta2020"), (&b, "alpha2020"), (&c, "Mu2020"), (&d, "beta2020")] {
        lib.set_cite_key(id.clone(), key.into()).unwrap();
    }
    assert_eq!(ids(SortKey::CiteKey), vec![b.clone(), d.clone(), c.clone(), a.clone()]);
    // most highlights first
    let mark = |paper: &str, quote: &str| {
        lib.save_annotation(Annotation {
            id: String::new(),
            paper_id: paper.into(),
            kind: AnnotationKind::Highlight,
            color: "yellow".into(),
            location: "epub:ch01.xhtml".into(),
            position: "{}".into(),
            quote: quote.into(),
            prefix: String::new(),
            suffix: String::new(),
            note: String::new(),
            created: 0,
            modified: 0,
            spans: String::new(),
        })
        .unwrap();
    };
    mark(&c, "one");
    mark(&c, "two");
    mark(&c, "three");
    mark(&a, "one");
    mark(&a, "two");
    mark(&d, "one");
    assert_eq!(ids(SortKey::Highlights), vec![c.clone(), a.clone(), d.clone(), b.clone()]);
    // Must Read, then unread, then read
    lib.set_read(a.clone(), true).unwrap();
    lib.set_read(c.clone(), true).unwrap();
    lib.set_must_read(d.clone(), true).unwrap();
    let by_status = ids(SortKey::Status);
    assert_eq!(by_status[0], d);
    assert_eq!(by_status[1], b);
    assert_eq!(by_status[2..].iter().collect::<std::collections::BTreeSet<_>>(), [&a, &c].into_iter().collect());
}

#[test]
fn must_read_list() {
    let root = tmp();
    let lib = open(&root, "mac");
    let mut m = sample();
    m.doi = "10.1/mr".into();
    let p = lib.add_paper(m, None, None, None).unwrap();
    let only = |lib: &Library| lib.full_papers(PaperFilter { must_read_only: true, ..Default::default() }, SortKey::Added).len();
    assert_eq!(only(&lib), 0);
    // on the list: also unread
    lib.set_read(p.id.clone(), true).unwrap();
    lib.set_must_read(p.id.clone(), true).unwrap();
    let q = lib.paper(p.id.clone()).unwrap();
    assert!(q.must_read && !q.read);
    assert_eq!(only(&lib), 1);
    // opening it keeps it on the list
    lib.mark_opened(p.id.clone()).unwrap();
    let q = lib.paper(p.id.clone()).unwrap();
    assert!(q.must_read && q.read);
    // marking it read takes it off
    lib.set_read(p.id.clone(), false).unwrap();
    lib.set_read(p.id.clone(), true).unwrap();
    assert!(!lib.paper(p.id.clone()).unwrap().must_read);
    assert_eq!(only(&lib), 0);
    // syncs to another device
    lib.set_must_read(p.id.clone(), true).unwrap();
    let phone = open(&root, "phone");
    assert!(phone.paper(p.id.clone()).unwrap().must_read);
}

// ---- highlights by quote, and across the library ----

/// A small two-section EPUB like the converter's (body text with inline markup, a script, entities).
fn tiny_epub() -> Vec<u8> {
    use std::io::Write;
    use zip::write::SimpleFileOptions;
    let mut zw = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let o = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let mut add = |name: &str, data: &str| {
        zw.start_file(name, o).unwrap();
        zw.write_all(data.as_bytes()).unwrap();
    };
    add("mimetype", "application/epub+zip");
    add("META-INF/container.xml", r#"<?xml version="1.0"?><container><rootfiles><rootfile full-path="EPUB/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#);
    add("EPUB/content.opf", r#"<package><manifest><item id="c1" href="text/ch01.xhtml" media-type="application/xhtml+xml"/><item id="c2" href="text/ch02.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="c1"/><itemref idref="c2"/></spine></package>"#);
    let page = |body: &str| format!("<?xml version=\"1.0\"?>\n<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>t</title><style>p {{ x: 1 }}</style></head><body>\n{body}\n</body></html>");
    add("EPUB/text/ch01.xhtml", &page("<h1>Introduction</h1>\n<p>Strains of <i>Escherichia</i>\n   coli grew &amp; divided within 20&#160;min.</p>\n<script>var t = 'grew';</script>\n<p>The cells were washed twice.</p>"));
    add("EPUB/text/ch02.xhtml", &page("<h2>Methods</h2>\n<p>Before imaging, the cells were washed twice.</p>\n<p>Results are “robust” — see <a href=\"#f1\">Fig.&#160;2</a>.</p>"));
    drop(add);
    zw.finish().unwrap().into_inner()
}

#[test]
fn highlights_by_quote() {
    let root = tmp().join("lib");
    let lib = open(&root, "mac");
    let p = lib.add_paper(sample(), None, Some(tiny_epub()), None).unwrap();
    let book = lib.open_epub(p.id.clone()).unwrap();
    // the coordinate system: the page's body text, as the reader's textNodes() join it
    let text = highlight::dom_text(&std::fs::read_to_string(&book.combined).unwrap());
    assert!(text.contains("Strains of Escherichia\n   coli grew & divided within 20\u{a0}min."));
    assert!(!text.contains("var t"), "script text is not page text");

    // across inline markup, with whitespace and the no-break space written as plain spaces
    let a = lib.add_highlight(p.id.clone(), "Escherichia coli grew & divided within 20 min".into(), None, "green".into(), "".into()).unwrap();
    assert_eq!(a.location, "epub");
    assert_eq!(a.quote, "Escherichia\n   coli grew & divided within 20\u{a0}min");
    assert_eq!(a.kind, AnnotationKind::Highlight);
    assert_eq!(a.color, "green");
    // position: UTF-16 offset of the quote in the page text; prefix and suffix are the text around it
    let start: usize = a.position.parse().unwrap();
    let utf16: Vec<u16> = text.encode_utf16().collect();
    assert_eq!(String::from_utf16(&utf16[start..start + a.quote.encode_utf16().count()]).unwrap(), a.quote);
    assert!(a.prefix.ends_with("Strains of ") && text.contains(&format!("{}{}{}", a.prefix, a.quote, a.suffix)));

    // across a paragraph boundary and with straight quotes / hyphen for curly quotes / em dash
    let b = lib.add_highlight(p.id.clone(), "Results are \"robust\" - see Fig. 2".into(), None, "".into(), "check this".into()).unwrap();
    assert_eq!(b.quote, "Results are “robust” — see Fig.\u{a0}2");
    assert_eq!((b.kind, b.color.as_str()), (AnnotationKind::Note, "yellow"));

    // ambiguous: twice in the paper, until the text before it picks one
    let err = lib.add_highlight(p.id.clone(), "the cells were washed twice".into(), None, "".into(), "".into()).unwrap_err();
    assert!(err.to_string().contains("occurs 2 times"), "{err}");
    let c = lib.add_highlight(p.id.clone(), "the cells were washed twice".into(), Some("Before imaging,".into()), "pink".into(), "".into()).unwrap();
    assert!(c.prefix.ends_with("Before imaging, "));
    let c_start: usize = c.position.parse().unwrap();
    assert!(c_start > start);
    // not there at all: says how far it matched
    let err = lib.add_highlight(p.id.clone(), "Strains of Escherichia coli died".into(), None, "".into(), "".into()).unwrap_err();
    assert!(err.to_string().contains("continues"), "{err}");
    assert!(lib.add_highlight(p.id.clone(), "grew".into(), None, "purple".into(), "".into()).is_err());

    // listing across the library: newest first, by colour, words in quote or note, tag
    let other = lib.add_paper(PaperMeta { title: "Another paper".into(), doi: "10.1/other".into(), ..Default::default() }, None, None, None).unwrap();
    lib.save_annotation(Annotation {
        id: String::new(), paper_id: other.id.clone(), kind: AnnotationKind::Note, color: "agent".into(),
        location: "paper".into(), position: String::new(), quote: String::new(), prefix: String::new(),
        suffix: String::new(), note: "Compare with E. coli growth".into(), created: 0, modified: 0, spans: String::new(),
    }).unwrap();
    let all = lib.find_annotations(Default::default());
    assert_eq!(all.len(), 4);
    assert!(all.windows(2).all(|w| w[0].created >= w[1].created));
    let f = |filter: highlight::AnnotationFilter| lib.find_annotations(filter).into_iter().map(|a| a.id).collect::<Vec<_>>();
    assert_eq!(f(highlight::AnnotationFilter { color: Some("Green".into()), ..Default::default() }), vec![a.id.clone()]);
    assert_eq!(f(highlight::AnnotationFilter { query: Some("ESCHERICHIA divided".into()), ..Default::default() }), vec![a.id.clone()]);
    assert_eq!(f(highlight::AnnotationFilter { query: Some("check".into()), ..Default::default() }), vec![b.id.clone()]);
    assert_eq!(f(highlight::AnnotationFilter { paper: Some(other.id.clone()), ..Default::default() }).len(), 1);
    lib.set_tag(other.id.clone(), "growth".into(), true).unwrap();
    assert_eq!(f(highlight::AnnotationFilter { tag: Some("growth".into()), ..Default::default() }).len(), 1);
    assert_eq!(lib.annotation(c.id.clone()).unwrap().color, "pink");

    // highlights and notes are in the library search
    let hits = lib.search("robust".into(), 10).unwrap();
    assert!(hits.iter().any(|h| h.paper.id == p.id));
    let hits = lib.search("growth compare".into(), 10).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].paper.id, other.id);

    // the full text stands in when there is no reading view
    let ft = lib.add_paper(PaperMeta { title: "Text only".into(), doi: "10.1/ft".into(), ..Default::default() }, None, None, Some("Line one.\nWe measured lactate in CSF.\n".into())).unwrap();
    let d = lib.add_highlight(ft.id.clone(), "measured lactate in  CSF".into(), None, "blue".into(), "".into()).unwrap();
    assert_eq!((d.location.as_str(), d.quote.as_str()), ("pdf", "measured lactate in CSF"));
    let none = lib.add_paper(PaperMeta { title: "Nothing".into(), doi: "10.1/none".into(), ..Default::default() }, None, None, None).unwrap();
    assert!(lib.add_highlight(none.id, "anything at all".into(), None, "".into(), "".into()).is_err());
}

#[test]
fn highlight_heard_marks_the_sentence_being_read() {
    let root = tmp().join("lib");
    let lib = open(&root, "mac");
    let ft = lib.add_paper(PaperMeta { title: "Listening".into(), doi: "10.1/listen".into(), ..Default::default() }, None, None,
        Some("Methods. Cells were washed twice. They were imaged at 4 h.\nResults. Cells were washed twice. Growth slowed.\n".into())).unwrap();
    let para = "Results. Cells were washed twice. Growth slowed.";
    // the voice is two words into "Growth slowed.": the sentence just heard is meant
    let a = lib.highlight_heard(ft.id.clone(), para.into(), "Results. Cells were washed twice. Growth".into(), 0.0).unwrap();
    assert_eq!((a.quote.as_str(), a.color.as_str()), ("Cells were washed twice.", "yellow"));
    // twice in the paper: the paragraph's words before it pick the second
    assert!(a.prefix.ends_with("Results. "), "{}", a.prefix);
    // asked again: the same highlight, not a second
    let again = lib.highlight_heard(ft.id.clone(), para.into(), "".into(), 0.5).unwrap();
    assert_eq!(again.id, a.id);
    assert_eq!(lib.annotations(ft.id.clone()).len(), 1);
    let b = lib.highlight_heard(ft.id.clone(), para.into(), "".into(), 1.0).unwrap();
    assert_eq!(b.quote, "Growth slowed.");
    assert!(lib.highlight_heard(ft.id, "   ".into(), "".into(), 0.5).is_err());
}

#[test]
fn dom_text_like_the_page() {
    let x = "<html><head><title>x</title></head><body class=\"c\"><p a=\"1>2\">A<!-- no --><b>B</b>&lt;&#x41;&unknown;</p><style>s{}</style><br/>C</body></html>";
    assert_eq!(highlight::dom_text(x), "AB<A&unknown;C");
}

#[test]
fn abstracts_keep_less_than_signs() {
    // NEJM via Crossref: "P<0.001" was taken for the start of a tag and half the abstract vanished
    let a = metadata::strip_tags("<jats:p>Recurrence-free survival was 82.2% vs 70.0% (two-sided P&lt;0.001; hazard ratio, 0.62). Distant metastasis &gt; 1 site.</jats:p><jats:sec><jats:title>Conclusions</jats:title><jats:p>Adjuvant therapy prolonged survival.</jats:p></jats:sec>");
    assert!(a.contains("(two-sided P<0.001; hazard ratio, 0.62)"), "{a}");
    assert!(a.contains("Distant metastasis > 1 site."), "{a}");
    assert!(a.contains("Conclusions Adjuvant therapy prolonged survival."), "{a}");
    // already-decoded text with a bare "<" and ">" around words
    let b = metadata::strip_tags("<p>Patients with n<5 lesions and age >60 years.</p> <i>P</i> < 0.05 <br/>done");
    assert_eq!(b, "Patients with n<5 lesions and age >60 years. P < 0.05 done");
}

#[test]
fn orcid_ids_are_checked() {
    use metadata::normalize_orcid as n;
    let ok = Some("0000-0002-1825-0097".to_string());
    assert_eq!(n("0000-0002-1825-0097"), ok);
    assert_eq!(n(" https://orcid.org/0000-0002-1825-0097 "), ok);
    assert_eq!(n("orcid:0000000218250097"), ok);
    assert_eq!(n("ORCID: 0000-0002-1825-0097"), ok);
    // check digit X
    assert_eq!(n("0000-0002-1694-233x"), Some("0000-0002-1694-233X".to_string()));
    assert_eq!(n("0000-0001-5109-3700"), Some("0000-0001-5109-3700".to_string()));
    // wrong check digit, too short, letters
    assert_eq!(n("0000-0002-1825-0098"), None);
    assert_eq!(n("0000-0002-1825-009"), None);
    assert_eq!(n("0000-000A-1825-0097"), None);
    assert_eq!(n("Jane Smith"), None);
    assert_eq!(n(""), None);
}

#[test]
fn author_watch_values() {
    use metadata::{author_ref, AuthorRef};
    assert_eq!(author_ref("0000-0002-1825-0097"), AuthorRef::Orcid("0000-0002-1825-0097".into()));
    assert_eq!(author_ref("orcid:0000-0002-1825-0097"), AuthorRef::Orcid("0000-0002-1825-0097".into()));
    assert_eq!(author_ref("https://orcid.org/0000-0002-1825-0097"), AuthorRef::Orcid("0000-0002-1825-0097".into()));
    assert_eq!(author_ref("A5023888391"), AuthorRef::OpenAlex("A5023888391".into()));
    assert_eq!(author_ref("https://openalex.org/A5023888391"), AuthorRef::OpenAlex("A5023888391".into()));
    assert_eq!(author_ref("https://openalex.org/authors/a5023888391/"), AuthorRef::OpenAlex("A5023888391".into()));
    // names stay names (even short or odd ones)
    assert_eq!(author_ref("Josiah Carberry"), AuthorRef::Name("Josiah Carberry".into()));
    assert_eq!(author_ref("Abe"), AuthorRef::Name("Abe".into()));
    assert_eq!(author_ref("A123"), AuthorRef::OpenAlex("A123".into()));
    assert_eq!(author_ref("A12"), AuthorRef::Name("A12".into()));
    // a malformed ORCID iD is not an id
    assert_eq!(author_ref("0000-0002-1825-0098"), AuthorRef::Name("0000-0002-1825-0098".into()));
}

#[test]
fn coauthors_from_works() {
    let w = serde_json::json!({"results": [
        {"authorships": [
            {"author": {"id": "https://openalex.org/A1", "display_name": "Me", "orcid": "https://orcid.org/0000-0002-1825-0097"}},
            {"author": {"id": "https://openalex.org/A2", "display_name": "Ann", "orcid": "https://orcid.org/0000-0001-5109-3700"}},
            {"author": {"id": "https://openalex.org/A3", "display_name": "Bo", "orcid": null}}]},
        {"authorships": [
            {"author": {"id": "https://openalex.org/A9", "display_name": "Me again", "orcid": "https://orcid.org/0000-0002-1825-0097"}},
            {"author": {"id": "https://openalex.org/A3", "display_name": "Bo", "orcid": null}},
            {"author": {"id": "https://openalex.org/A3", "display_name": "Bo", "orcid": null}}]}
    ]});
    let c = metadata::coauthors(&w, "A1", "0000-0002-1825-0097", 10);
    assert_eq!(c.iter().map(|x| (x.name.as_str(), x.shared)).collect::<Vec<_>>(), vec![("Bo", 2), ("Ann", 1)]);
    assert_eq!(c[1].orcid, "0000-0001-5109-3700");
    assert_eq!(c[0].openalex_id, "A3");
}

#[test]
#[ignore] // network: LUNTA_LIVE_OPENALEX=1 cargo test orcid_profile_online -- --ignored --nocapture
fn orcid_profile_online() {
    let p = metadata::orcid_profile("0000-0002-1825-0097").unwrap();
    println!("{} {} works={} cited={} recent={} top={} coauthors={:?}", p.name, p.openalex_id, p.works_count, p.cited_by_count,
             p.works.len(), p.most_cited.len(), p.coauthors.iter().map(|c| (&c.name, c.shared, &c.orcid)).collect::<Vec<_>>());
    for w in p.works.iter().take(5) { println!("  {} | {} | {}", w.meta.date, w.meta.doi, w.meta.title); }
    let by = metadata::watch_new(metadata::WatchKind::Author, "orcid:0000-0002-1825-0097", "2000-01-01", 5).unwrap();
    println!("author watch by ORCID: {}", by.len());
    let by = metadata::watch_new(metadata::WatchKind::Author, &p.openalex_id, "2000-01-01", 5).unwrap();
    println!("author watch by OpenAlex id: {}", by.len());
    if let Some(w) = p.most_cited.iter().find(|w| !w.meta.doi.is_empty()) {
        let c = metadata::citing_new(&w.meta.doi, &p.openalex_id, "2000-01-01", 5).unwrap();
        println!("citing {} (without self): {}", w.meta.doi, c.len());
    }
    assert!(!p.openalex_id.is_empty());
}

// ---- citations for Word and Google Docs ----

/// A small author–date CSL style, written into the style cache so tests stay offline.
const TEST_AUTHOR_DATE: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<style xmlns="http://purl.org/net/xbiblio/csl" class="in-text" version="1.0" default-locale="en-US">
  <info><title>Test Author Date</title><id>http://www.zotero.org/styles/test-author-date</id><updated>2024-01-01T00:00:00+00:00</updated></info>
  <macro name="author"><names variable="author"><name form="short" and="symbol" et-al-min="3" et-al-use-first="1"/></names></macro>
  <macro name="year"><date variable="issued"><date-part name="year"/></date></macro>
  <citation disambiguate-add-year-suffix="true">
    <sort><key macro="author"/><key macro="year"/></sort>
    <layout prefix="(" suffix=")" delimiter="; "><text macro="author"/><text prefix=", " macro="year"/></layout>
  </citation>
  <bibliography>
    <sort><key macro="author"/><key macro="year"/></sort>
    <layout suffix="."><names variable="author"><name name-as-sort-order="all" initialize-with=". "/></names><text prefix=" (" suffix=")" macro="year"/><text prefix=". " variable="title"/><text prefix=". " variable="container-title" font-style="italic"/></layout>
  </bibliography>
</style>"#;

/// A small numbered CSL style (citation-number, superscript).
const TEST_NUMERIC: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<style xmlns="http://purl.org/net/xbiblio/csl" class="in-text" version="1.0" default-locale="en-US">
  <info><title>Test Numeric</title><id>http://www.zotero.org/styles/test-numeric</id><updated>2024-01-01T00:00:00+00:00</updated></info>
  <citation collapse="citation-number">
    <sort><key variable="citation-number"/></sort>
    <layout vertical-align="sup" delimiter=","><text variable="citation-number"/></layout>
  </citation>
  <bibliography second-field-align="flush">
    <layout suffix="."><text variable="citation-number" suffix=". "/><names variable="author"><name initialize-with=""/></names><text prefix=" " variable="title"/></layout>
  </bibliography>
</style>"#;

fn csl_cache_with_test_styles() -> PathBuf {
    let dir = tmp();
    std::fs::create_dir_all(dir.join("csl")).unwrap();
    std::fs::write(dir.join("csl/test-author-date.csl"), TEST_AUTHOR_DATE).unwrap();
    std::fs::write(dir.join("csl/test-numeric.csl"), TEST_NUMERIC).unwrap();
    dir
}

fn paper_with(id: &str, title: &str, authors: &[&str], date: &str) -> Paper {
    let mut m = sample();
    m.title = title.into();
    m.authors = authors.iter().map(|a| a.to_string()).collect();
    m.date = date.into();
    m.doi = String::new();
    Paper {
        id: id.into(),
        meta: m,
        added: 0,
        modified: 0,
        has_pdf: false,
        has_epub: false,
        has_audio: false,
        read: false,
        starred: false,
        must_read: false,
        collections: vec![],
        tags: vec![],
        annotation_count: 0,
        cite_key: String::new(),
        keep_from_ai: false, no_lookups: false,
    }
}

#[test]
fn csl_titles_with_markup_characters_and_other_scripts() {
    let dir = csl_cache_with_test_styles();
    let cache = dir.to_str().unwrap();
    let titles = [
        "Signals <10 Hz & the \"quiet\" cortex: 'A' < B",
        "单细胞转录组 of the mouse brain",
        "Ωmega-3 and β-cells in Αθήνα",
        "Solving $x^2 + y^2 = z^2$ with A* search",
        "Tags like <i>not italic</i> stay text",
    ];
    let papers: Vec<Paper> = titles.iter().enumerate().map(|(i, t)| paper_with(&format!("p{i}"), t, &["Ada Lee"], &format!("20{:02}", 10 + i))).collect();
    let cites: Vec<Vec<String>> = papers.iter().map(|p| vec![p.id.clone()]).collect();
    let r = csl::render(cache, "test-author-date", &papers, &cites).unwrap();
    assert_eq!(r.style_title, "Test Author Date");
    assert_eq!(r.citations.len(), 5);
    assert_eq!(r.citations[0].text, "(Lee, 2010)");
    assert_eq!(r.bibliography.len(), 5);
    let all = r.bibliography.iter().map(|e| e.text.clone()).collect::<Vec<_>>().join("\n");
    for t in &titles {
        assert!(all.contains(t), "{t} missing in\n{all}");
    }
    // the journal in italics, the prefix's ". " outside them
    assert!(all.contains("brain. *Cell*."), "{all}");
    assert!(!all.contains("&amp;") && !all.contains("&lt;") && !all.contains("&quot;"), "entities left in\n{all}");
}

#[test]
fn csl_year_suffixes_numbers_and_empty_citations() {
    let dir = csl_cache_with_test_styles();
    let cache = dir.to_str().unwrap();
    let a = paper_with("a", "Alpha paper on cells", &["Jane Smith"], "2020");
    let b = paper_with("b", "Beta paper on cells", &["Jane Smith"], "2020");
    let c = paper_with("c", "Gamma paper", &["Ola Nordmann", "Kari Nordmann", "Per Hansen"], "2019");
    let papers = [a.clone(), b.clone(), c.clone()];
    let r = csl::render(cache, "test-author-date", &papers, &[vec!["a".into()], vec!["b".into()], vec!["c".into()]]).unwrap();
    assert_eq!(r.citations[0].text, "(Smith, 2020a)", "{:?}", r.citations);
    assert_eq!(r.citations[1].text, "(Smith, 2020b)");
    assert_eq!(r.citations[2].text, "(Nordmann et al., 2019)");
    // numbered: by first citation, repeated papers keep their number, a citation of nobody is empty
    let cites = vec![vec!["c".into(), "a".into()], vec!["b".into()], vec!["a".into()], vec!["gone".into()], vec!["a".into(), "b".into(), "c".into()]];
    let r = csl::render(cache, "test-numeric", &papers, &cites).unwrap();
    let texts: Vec<&str> = r.citations.iter().map(|c| c.text.as_str()).collect();
    assert_eq!(texts, ["1,2", "3", "2", "", "1–3"], "{:?}", r.citations);
    assert!(r.citations[0].superscript);
    assert_eq!(r.bibliography.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["c", "a", "b"]);
}

#[test]
fn documents_cite_papers_the_library_lacks() {
    let root = tmp().join("lib");
    let lib = open(&root, "mac");
    let dir = csl_cache_with_test_styles();
    let mut m = sample();
    m.doi = "10.1000/Kept".into();
    let kept = lib.add_paper(m.clone(), None, None, None).unwrap();
    // a merged duplicate (old id), found by DOI or by title
    assert_eq!(lib.find_cited("https://doi.org/10.1000/kept".into(), String::new()).map(|p| p.id), Some(kept.id.clone()));
    assert_eq!(lib.find_cited(String::new(), m.title.to_uppercase()).map(|p| p.id), Some(kept.id.clone()));
    assert!(lib.find_cited(String::new(), "Short".into()).is_none());
    assert!(lib.find_cited("10.1/none".into(), "Some other long title that nobody has".into()).is_none());
    // a paper only the document knows: formatted from its details
    let mut gone = sample();
    gone.title = "Deleted & <gone>".into();
    gone.authors = vec!["Ludwig van Beethoven".into()];
    gone.date = "1808".into();
    let apa = format_citation(gone.clone(), CitationStyle::Apa);
    assert!(apa.starts_with("van Beethoven, L. (1808). Deleted & <gone>."), "{apa}");
    assert_eq!(family_name("Ludwig van Beethoven".into()), "van Beethoven");
    assert_eq!(family_name("Langseth, Christoffer M.".into()), "Langseth");
    assert_eq!(family_name("WHO".into()), "WHO");
    let r = lib
        .cite_csl_with(
            dir.to_string_lossy().into(),
            "test-numeric".into(),
            vec![vec!["old-id".into(), kept.id.clone()], vec!["unknown".into()]],
            vec![CitedPaper { id: "old-id".into(), meta: gone }],
        )
        .unwrap();
    assert_eq!(r.citations[0].text, "1,2");
    assert_eq!(r.citations[1].text, "");
    assert_eq!(r.bibliography.len(), 2);
    assert!(r.bibliography[0].text.contains("Deleted & <gone>"), "{:?}", r.bibliography);
}

// ---- citation keys ----

fn sample_doi(doi: &str) -> PaperMeta {
    PaperMeta { doi: doi.into(), ..sample() }
}

fn keys_of(lib: &Library) -> Vec<(String, String)> {
    lib.full_papers(PaperFilter::default(), SortKey::Added).into_iter().map(|p| (p.id, p.cite_key)).collect::<std::collections::BTreeMap<_, _>>().into_iter().collect()
}

#[test]
fn cite_keys_are_fixed_and_unique() {
    let root = tmp().join("lib");
    let mac = open(&root, "mac");
    let a = mac.add_paper(sample_doi("10.1/a"), None, None, None).unwrap();
    let b = mac.add_paper(sample_doi("10.1/b"), None, None, None).unwrap();
    assert_eq!(a.cite_key, "Kukanja2024cellular");
    assert_eq!(b.cite_key, "Kukanja2024cellulara");

    // the same key in every export, whatever else is in it and in which order
    assert!(mac.export_bibtex(vec![b.id.clone()]).contains("@article{Kukanja2024cellulara,"));
    let both = mac.export_bibtex(vec![b.id.clone(), a.id.clone()]);
    assert!(both.contains("@article{Kukanja2024cellular,") && both.contains("@article{Kukanja2024cellulara,"), "{both}");
    assert_eq!(mac.latex_cite(vec![a.id.clone(), b.id.clone()]), "\\cite{Kukanja2024cellular,Kukanja2024cellulara}");
    assert_eq!(mac.latex_cite(vec!["nope".into()]), "");

    // editing the details doesn't change it
    let mut m = sample_doi("10.1/a");
    m.title = "A different title".into();
    m.authors = vec!["Someone Else".into()];
    mac.update_meta(a.id.clone(), m).unwrap();
    assert_eq!(mac.paper(a.id.clone()).unwrap().cite_key, "Kukanja2024cellular");
    // a new paper with that base still gets a free key
    let c = mac.add_paper(sample_doi("10.1/c"), None, None, None).unwrap();
    assert_eq!(c.cite_key, "Kukanja2024cellularb");
    // deleting one doesn't move the others
    mac.delete_paper(a.id.clone()).unwrap();
    assert_eq!(mac.paper(b.id.clone()).unwrap().cite_key, "Kukanja2024cellulara");
    assert_eq!(mac.paper(c.id.clone()).unwrap().cite_key, "Kukanja2024cellularb");

    // the user's own key: checked, unique without case, kept
    assert!(mac.set_cite_key(b.id.clone(), "has space".into()).is_err());
    assert!(mac.set_cite_key(b.id.clone(), "x{y}".into()).is_err());
    assert!(mac.set_cite_key(b.id.clone(), "Müller".into()).is_err());
    assert!(mac.set_cite_key(b.id.clone(), "".into()).is_err());
    assert!(mac.set_cite_key(b.id.clone(), "kukanja2024CELLULARB".into()).is_err());
    assert!(mac.set_cite_key("nope".into(), "free".into()).is_err());
    assert_eq!(mac.set_cite_key(b.id.clone(), " kukanja:ms-2024 ".into()).unwrap(), "kukanja:ms-2024");
    assert_eq!(mac.set_cite_key(b.id.clone(), "kukanja:ms-2024".into()).unwrap(), "kukanja:ms-2024");
    // freeing a key doesn't hand it to another paper
    assert_eq!(mac.paper(c.id.clone()).unwrap().cite_key, "Kukanja2024cellularb");
    let again = open(&root, "mac");
    assert_eq!(again.paper(b.id.clone()).unwrap().cite_key, "kukanja:ms-2024");
    assert!(again.export_bibtex(vec![b.id.clone()]).contains("@article{kukanja:ms-2024,"));

    // accents are folded, other scripts left out
    let d = mac
        .add_paper(PaperMeta { title: "Über die Natur".into(), authors: vec!["José Müller-Lüdenscheidt".into()], date: "1999".into(), ..Default::default() }, None, None, None)
        .unwrap();
    assert_eq!(d.cite_key, "MullerLudenscheidt1999uber");
    let e = mac.add_paper(PaperMeta { title: "神经 networks".into(), authors: vec!["王 伟".into()], date: "2020".into(), ..Default::default() }, None, None, None).unwrap();
    assert_eq!(e.cite_key, "anon2020networks");
    for k in [&d.cite_key, &e.cite_key] {
        assert!(export::check_cite_key(k).is_ok());
    }
    assert_eq!((export::key_suffix(1), export::key_suffix(26), export::key_suffix(27)), ("a".into(), "z".into(), "aa".into()));
}

#[test]
fn thin_details_get_their_key_once_filled_in() {
    let root = tmp().join("lib");
    let mac = open(&root, "mac");
    let p = mac.add_paper(PaperMeta { title: "Draft from a PDF".into(), ..Default::default() }, None, None, None).unwrap();
    assert_eq!(p.cite_key, "anondraft");
    mac.update_meta(p.id.clone(), sample()).unwrap();
    assert_eq!(mac.paper(p.id.clone()).unwrap().cite_key, "Kukanja2024cellular");
    // once used, it stays
    assert_eq!(mac.cite_keys(vec![p.id.clone()]), vec!["Kukanja2024cellular".to_string()]);
    mac.update_meta(p.id.clone(), PaperMeta { title: "Other".into(), ..Default::default() }).unwrap();
    assert_eq!(mac.paper(p.id.clone()).unwrap().cite_key, "Kukanja2024cellular");
}

/// Papers added by a version without citation keys (no `SetCiteKey` in the logs).
fn legacy_library(root: &PathBuf) -> (String, String) {
    std::fs::create_dir_all(root.join("ops")).unwrap();
    let ops: Vec<store::Op> = [("p-old", 1000, "10.1/old"), ("p-new", 2000, "10.1/new")]
        .into_iter()
        .map(|(id, at, doi)| store::Op { at, device: "old".into(), kind: OpKind::AddPaper { paper: id.into(), meta: sample_doi(doi) } })
        .collect();
    let text: String = ops.iter().map(|o| serde_json::to_string(o).unwrap() + "\n").collect();
    std::fs::write(root.join("ops/old.jsonl"), text).unwrap();
    ("p-old".into(), "p-new".into())
}

fn copy_log(from: &PathBuf, to: &PathBuf, device: &str) {
    std::fs::copy(from.join(format!("ops/{device}.jsonl")), to.join(format!("ops/{device}.jsonl"))).unwrap();
}

#[test]
fn legacy_keys_agree_across_devices() {
    let root = tmp().join("lib");
    let (old, new) = legacy_library(&root);
    // a second device with the same synced logs, kept apart to act at the same time
    let root2 = tmp().join("lib");
    std::fs::create_dir_all(root2.join("ops")).unwrap();
    copy_log(&root, &root2, "old");
    let mac = open(&root, "mac");
    let phone = open(&root2, "phone");
    let want = vec![(new.clone(), "Kukanja2024cellulara".to_string()), (old.clone(), "Kukanja2024cellular".to_string())];
    assert_eq!(keys_of(&mac), want);
    assert_eq!(keys_of(&phone), want);

    // both use the keys at the same time (fixing them): they write the same keys
    mac.export_bibtex(vec![new.clone()]);
    phone.latex_cite(vec![old.clone(), new.clone()]);
    copy_log(&root, &root2, "mac");
    copy_log(&root2, &root, "phone");
    mac.refresh().unwrap();
    phone.refresh().unwrap();
    assert_eq!(keys_of(&mac), want);
    assert_eq!(keys_of(&phone), want);
}

#[test]
fn legacy_keys_stay_through_edits_and_deletes() {
    let root = tmp().join("lib");
    let (old, new) = legacy_library(&root);
    let mac = open(&root, "mac");
    let phone = open(&root, "phone");
    // an edit on the phone keeps the old paper's key (and so the newer one's)
    let mut m = sample_doi("10.1/old");
    m.authors = vec!["Ada Lovelace".into()];
    phone.update_meta(old.clone(), m).unwrap();
    assert_eq!(phone.paper(old.clone()).unwrap().cite_key, "Kukanja2024cellular");
    mac.refresh().unwrap();
    assert_eq!(mac.paper(old.clone()).unwrap().cite_key, "Kukanja2024cellular");
    assert_eq!(mac.paper(new.clone()).unwrap().cite_key, "Kukanja2024cellulara");
    // deleting the old paper doesn't hand its key to the newer one
    mac.delete_paper(old.clone()).unwrap();
    assert_eq!(mac.paper(new.clone()).unwrap().cite_key, "Kukanja2024cellulara");
    phone.refresh().unwrap();
    assert_eq!(phone.paper(new.clone()).unwrap().cite_key, "Kukanja2024cellulara");

    // the same when nothing was fixed before the delete
    let root = tmp().join("lib");
    let (old, new) = legacy_library(&root);
    let mac = open(&root, "mac");
    // (deleted for good: the same as moving it to Recently Deleted, for the keys)
    mac.delete_paper_now(old).unwrap();
    assert_eq!(mac.paper(new.clone()).unwrap().cite_key, "Kukanja2024cellulara");
    assert_eq!(open(&root, "phone").paper(new).unwrap().cite_key, "Kukanja2024cellulara");
}

#[test]
fn concurrent_keys_resolve_the_same_everywhere() {
    // two devices offline add different papers with the same base key
    let (r1, r2) = (tmp().join("lib"), tmp().join("lib"));
    let mac = open(&r1, "mac");
    let phone = open(&r2, "phone");
    let p = mac.add_paper(sample_doi("10.1/mac"), None, None, None).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    let q = phone.add_paper(sample_doi("10.1/phone"), None, None, None).unwrap();
    assert_eq!((p.cite_key.as_str(), q.cite_key.as_str()), ("Kukanja2024cellular", "Kukanja2024cellular"));
    copy_log(&r1, &r2, "mac");
    copy_log(&r2, &r1, "phone");
    mac.refresh().unwrap();
    phone.refresh().unwrap();
    // the earlier claim keeps the key, on both
    let want = vec![(p.id.clone(), "Kukanja2024cellular".to_string()), (q.id.clone(), "Kukanja2024cellulara".to_string())];
    let sorted = |mut v: Vec<(String, String)>| { v.sort(); v };
    assert_eq!(sorted(keys_of(&mac)), sorted(want.clone()));
    assert_eq!(sorted(keys_of(&phone)), sorted(want));

    // a key the user sets syncs
    phone.set_cite_key(q.id.clone(), "castelo2024".into()).unwrap();
    copy_log(&r2, &r1, "phone");
    mac.refresh().unwrap();
    assert_eq!(mac.paper(q.id.clone()).unwrap().cite_key, "castelo2024");
    assert!(mac.set_cite_key(p.id.clone(), "Castelo2024".into()).is_err());
}

fn keyed_paper(meta: PaperMeta, key: &str) -> Paper {
    Paper {
        id: key.into(),
        meta,
        added: 0,
        modified: 0,
        has_pdf: false,
        has_epub: false,
        has_audio: false,
        read: false,
        starred: false,
        must_read: false,
        collections: vec![],
        tags: vec![],
        annotation_count: 0,
        cite_key: key.into(),
        keep_from_ai: false, no_lookups: false,
    }
}

#[test]
fn exports_by_work_type() {
    let grobid = PaperMeta {
        title: "GROBID: Combining Automatic Bibliographic Data Recognition and Term Extraction for Scholarship Publications".into(),
        authors: vec!["Patrice Lopez".into()],
        date: "2009".into(),
        journal: "Research and Advanced Technology for Digital Libraries".into(),
        series: "Lecture Notes in Computer Science".into(),
        pages: "473-474".into(),
        publisher: "Springer Berlin Heidelberg".into(),
        doi: "10.1007/978-3-642-04346-8_62".into(),
        work_type: "book-chapter".into(),
        ..Default::default()
    };
    let figures = PaperMeta {
        title: "PDFFigures 2.0: Mining Figures from Research Papers".into(),
        authors: vec!["Christopher Clark".into(), "Santosh Divvala".into()],
        date: "2016-06-19".into(),
        journal: "Proceedings of the 16th ACM/IEEE-CS on Joint Conference on Digital Libraries".into(),
        pages: "143-152".into(),
        publisher: "ACM".into(),
        doi: "10.1145/2910896.2910904".into(),
        work_type: "proceedings-article".into(),
        ..Default::default()
    };
    // as an older version stored it: no type, in capitals
    let kendall = PaperMeta {
        title: "A NEW MEASURE OF RANK CORRELATION".into(),
        authors: vec!["M. G. KENDALL".into()],
        date: "1938-06-01".into(),
        journal: "Biometrika".into(),
        volume: "30".into(),
        issue: "1-2".into(),
        pages: "81-93".into(),
        doi: "10.1093/biomet/30.1-2.81".into(),
        ..Default::default()
    };
    let nougat = PaperMeta {
        title: "Nougat: Neural Optical Understanding for Academic Documents".into(),
        authors: vec!["Lukas Blecher".into(), "Robert Stojnic".into()],
        date: "2023-08-25".into(),
        journal: "arXiv".into(),
        doi: "10.48550/arXiv.2308.13418".into(),
        arxiv: "2308.13418".into(),
        url: "https://arxiv.org/abs/2308.13418".into(),
        work_type: "posted-content".into(),
        ..Default::default()
    };
    // an older LNCS paper: the series as its journal, no type
    let crdt = PaperMeta {
        title: "Conflict-Free Replicated Data Types".into(),
        authors: vec!["Marc Shapiro".into()],
        date: "2011".into(),
        journal: "Lecture Notes in Computer Science".into(),
        ..Default::default()
    };
    let report = PaperMeta {
        title: "Web Annotation Data Model".into(),
        authors: vec!["World Wide Web Consortium".into()],
        date: "2017".into(),
        publisher: "W3C".into(),
        work_type: "report".into(),
        ..Default::default()
    };
    let papers: Vec<Paper> = [(grobid, "g"), (figures, "f"), (kendall, "k"), (nougat, "n"), (crdt, "c"), (report, "r")]
        .into_iter()
        .map(|(m, k)| keyed_paper(m, k))
        .collect();
    let bib = export::bibtex(&papers);
    let entry = |key: &str| bib.split("\n\n").find(|e| e.contains(&format!("{{{key},"))).unwrap().to_string();
    assert_eq!(
        entry("g"),
        "@inproceedings{g,\n  title = {{GROBID}: Combining Automatic Bibliographic Data Recognition and Term Extraction for Scholarship Publications},\n  author = {Lopez, Patrice},\n  booktitle = {Research and Advanced Technology for Digital Libraries},\n  series = {Lecture Notes in Computer Science},\n  year = {2009},\n  pages = {473--474},\n  publisher = {Springer Berlin Heidelberg},\n  doi = {10.1007/978-3-642-04346-8_62},\n}"
    );
    assert!(entry("f").starts_with("@inproceedings{f,\n  title = {{PDFFigures} 2.0: Mining Figures from Research Papers},"), "{}", entry("f"));
    assert!(entry("f").contains("booktitle = {Proceedings of the 16th ACM/IEEE-CS Joint Conference on Digital Libraries}"), "{}", entry("f"));
    assert_eq!(
        entry("k"),
        "@article{k,\n  title = {A New Measure of Rank Correlation},\n  author = {Kendall, M. G.},\n  journal = {Biometrika},\n  year = {1938},\n  volume = {30},\n  number = {1-2},\n  pages = {81--93},\n  doi = {10.1093/biomet/30.1-2.81},\n}"
    );
    assert_eq!(
        entry("n"),
        "@misc{n,\n  title = {Nougat: Neural Optical Understanding for Academic Documents},\n  author = {Blecher, Lukas and Stojnic, Robert},\n  howpublished = {arXiv preprint arXiv:2308.13418},\n  year = {2023},\n  doi = {10.48550/arXiv.2308.13418},\n  eprint = {2308.13418},\n  archivePrefix = {arXiv},\n  url = {https://arxiv.org/abs/2308.13418},\n}"
    );
    assert!(entry("c").starts_with("@inproceedings{c,") && entry("c").contains("booktitle = {Lecture Notes in Computer Science}"), "{}", entry("c"));
    assert!(entry("r").starts_with("@techreport{r,") && entry("r").contains("author = {{World Wide Web Consortium}}") && entry("r").contains("institution = {W3C}"), "{}", entry("r"));

    let ris = export::ris(&papers);
    assert!(ris.contains("TY  - CHAP\r\nAU  - Lopez, Patrice\r\nTI  - GROBID"), "{ris}");
    assert!(ris.contains("T2  - Research and Advanced Technology for Digital Libraries\r\nT3  - Lecture Notes in Computer Science\r\n"));
    assert!(ris.contains("TY  - CPAPER\r\n") && ris.contains("TY  - RPRT\r\nAU  - World Wide Web Consortium\r\n"));
    assert!(ris.contains("TI  - A New Measure of Rank Correlation\r\n"));
    // RIS and BibTeX read back with their types
    let back = import::parse_any(&ris);
    assert_eq!(back.iter().map(|e| e.meta.work_type.as_str()).collect::<Vec<_>>(), vec!["book-chapter", "proceedings-article", "journal-article", "journal-article", "proceedings-article", "report"]);
    assert_eq!(back[0].meta.series, "Lecture Notes in Computer Science");
    let back = import::parse_bibtex(&bib);
    assert_eq!(back.iter().map(|e| e.meta.work_type.as_str()).collect::<Vec<_>>(), vec!["proceedings-article", "proceedings-article", "journal-article", "posted-content", "proceedings-article", "report"]);
    assert_eq!((back[3].meta.arxiv.as_str(), back[3].meta.journal.as_str()), ("2308.13418", "arXiv"));

    // citations: conference papers "In" their proceedings, capitals fixed
    let apa = export::citation(&papers[1], CitationStyle::Apa);
    assert_eq!(apa, "Clark, C., & Divvala, S. (2016). PDFFigures 2.0: Mining Figures from Research Papers. In *Proceedings of the 16th ACM/IEEE-CS Joint Conference on Digital Libraries* (pp. 143–152). ACM. https://doi.org/10.1145/2910896.2910904");
    let van = export::citation(&papers[0], CitationStyle::Vancouver);
    assert_eq!(van, "Lopez P. GROBID: Combining Automatic Bibliographic Data Recognition and Term Extraction for Scholarship Publications. In: Research and Advanced Technology for Digital Libraries. Springer Berlin Heidelberg; 2009. p. 473-474. doi:10.1007/978-3-642-04346-8_62");
    let ieee = export::citation(&papers[1], CitationStyle::Ieee);
    assert!(ieee.contains("“PDFFigures 2.0: Mining Figures from Research Papers,” in *Proceedings of the 16th"), "{ieee}");
    assert!(!ieee.contains("vol."), "{ieee}");
    let k = export::citation(&papers[2], CitationStyle::Apa);
    assert!(k.starts_with("Kendall, M. G. (1938). A New Measure of Rank Correlation. *Biometrika*, *30*(1-2), 81–93."), "{k}");
    for style in CitationStyle::ALL {
        let c = export::citation(&papers[0], style);
        assert!(c.contains("Research and Advanced Technology for Digital Libraries"), "{style:?}: {c}");
    }
    // CSL item types
    let types: Vec<&str> = papers.iter().map(|p| csl::csl_type(&p.meta)).collect();
    assert_eq!(types, vec!["chapter", "paper-conference", "article-journal", "article", "paper-conference", "report"]);
}

#[test]
fn work_type_in_the_log_is_compatible() {
    // a log line from an older version (no work_type or series) reads with them empty
    let old = r#"{"at":1,"device":"old","op":"add_paper","paper":"p1","meta":{"title":"T","authors":["A B"],"date":"2020","journal":"Proceedings of the 2020 CHI Conference"}}"#;
    let op: store::Op = serde_json::from_str(old).unwrap();
    let store::OpKind::AddPaper { meta, .. } = op.kind else { panic!() };
    assert_eq!((meta.work_type.as_str(), meta.series.as_str()), ("", ""));
    assert_eq!(worktype::kind(&meta), worktype::Kind::Conference);
    // and a newer version's fields are skipped by a reader that doesn't know them (serde
    // ignores unknown fields, as older versions do with work_type and series)
    let newer = r#"{"title":"T","work_type":"report","series":"S","some_future_field":"x"}"#;
    let m: PaperMeta = serde_json::from_str(newer).unwrap();
    assert_eq!(m.work_type, "report");
    // a log with the new op and fields replays; the folder's extra entries are kept
    let root = tmp().join("lib");
    let lib = open(&root, "mac");
    let c = lib.create_collection("F".into(), None).unwrap();
    lib.set_collection_bib(c.id.clone(), "@misc{x, title={X}}".into()).unwrap();
    let again = open(&root, "phone");
    assert_eq!(again.collection_bib(c.id.clone()), "@misc{x, title={X}}");
    assert!(again.kept_bibtex(Some(c.id.clone())).unwrap().contains("@misc{x, title={X}}"));
    // a deleted folder has no .bib (its file is left as it was)
    again.delete_collection(c.id.clone()).unwrap();
    assert!(again.kept_bibtex(Some(c.id)).is_none());
}

#[test]
fn bibtex_letters_as_latex() {
    let names = "Paweł Szostek, Łukasz Bolikowski, Nuno Preguiça, Ångström Øre, Müller Straße, Dvořák Čapek, Íñigo Ğür, Œuvre Đorđe";
    let tex = export::latex_letters(names);
    assert_eq!(tex, "Pawe{\\l} Szostek, {\\L}ukasz Bolikowski, Nuno Pregui{\\c{c}}a, {\\r{A}}ngstr{\\\"o}m {\\O}re, M{\\\"u}ller Stra{\\ss}e, Dvo{\\v{r}}{\\'a}k {\\v{C}}apek, {\\'I}{\\~n}igo {\\u{G}}{\\\"u}r, {\\OE}uvre {\\DJ}or{\\dj}e");
    assert!(tex.is_ascii());
    // read back as they were
    assert_eq!(import::delatex(&tex), names);
    assert_eq!(import::delatex(&export::latex_letters("Rodríguez")), "Rodríguez");
}

#[test]
fn bibtex_titles_protect_only_what_must_stay() {
    // sentence case (Crossref's): no braces but for acronyms and proper nouns
    assert_eq!(export::bib_title("Robust annotation positioning in digital documents"), "Robust annotation positioning in digital documents");
    assert_eq!(
        export::bib_title("HTML papers on arXiv -- why it is important, and how we made it happen"),
        "{HTML} papers on {arXiv} -- why it is important, and how we made it happen"
    );
    assert_eq!(export::bib_title("Kendall's tau for Bayesian models of RNA-seq data in Sweden"), "Kendall's tau for {Bayesian} models of {RNA}-seq data in {Sweden}");
    assert_eq!(export::bib_title("CERMINE: automatic extraction of structured metadata"), "{CERMINE}: automatic extraction of structured metadata");
    // title case: only acronyms, words with capitals inside or with digits
    assert_eq!(export::bib_title("PDFFigures 2.0: Mining Figures from Research Papers"), "{PDFFigures} 2.0: Mining Figures from Research Papers");
    assert_eq!(
        export::bib_title("The Semantic Reader Project: Augmenting Scholarly Documents through AI-Powered Interactive Reading Interfaces"),
        "The Semantic Reader Project: Augmenting Scholarly Documents through {AI}-Powered Interactive Reading Interfaces"
    );
    assert_eq!(export::bib_title("Mutations in BRCA1 (CRISPR) on the iPhone, Qwen3 and S2ORC"), "Mutations in {BRCA1} ({CRISPR}) on the {iPhone}, {Qwen3} and {S2ORC}");
    assert_eq!(export::bib_title("Local-First Software: You Own Your Data"), "Local-First Software: You Own Your Data");
    // escaped and with LaTeX letters, inside and outside the braces
    assert_eq!(export::bib_title("R&D at Universität Zürich: the ÖBB_data set"), "{R\\&D} at Universit{\\\"a}t Z{\\\"u}rich: the {{\\\"O}BB\\_data} set");
    // read back as written
    assert_eq!(import::delatex(&export::bib_title("HTML papers on arXiv")), "HTML papers on arXiv");
}

#[test]
fn bibtex_long_author_lists() {
    let authors: Vec<String> = (1..=60).map(|i| format!("Given{i} Family{i}")).collect();
    let meta = PaperMeta { title: "Qwen3 Technical Report".into(), authors: authors.clone(), date: "2025".into(), arxiv: "2505.09388".into(), ..Default::default() };
    let p = keyed_paper(meta.clone(), "qwen3");
    // default: more than 15 authors, the first 10 and "and others"
    let bib = export::bibtex(&[p.clone()]);
    assert!(bib.contains("author = {Family1, Given1 and Family2, Given2 and Family3, Given3 and Family4, Given4 and Family5, Given5 and Family6, Given6 and Family7, Given7 and Family8, Given8 and Family9, Given9 and Family10, Given10 and others},"), "{bib}");
    assert!(!bib.contains("Family11"));
    // 15 authors are all written
    let fifteen = keyed_paper(PaperMeta { authors: authors[..15].to_vec(), ..meta.clone() }, "f");
    assert!(export::bibtex(&[fifteen]).contains("Family15, Given15},"));
    // the options: 0 never shortens; the shown count stays within the limit
    let all = export::bibtex_with(&[p.clone()], export::BibtexOptions { max_authors: 0, shown_authors: 3 }, &Default::default());
    assert!(all.contains("Family60, Given60}") && !all.contains("others"));
    let three = export::bibtex_with(&[p.clone()], export::BibtexOptions { max_authors: 3, shown_authors: 9 }, &Default::default());
    assert!(three.contains("author = {Family1, Given1 and Family2, Given2 and Family3, Given3 and others},"), "{three}");
    // read back: "others" isn't an author
    assert_eq!(import::parse_bibtex(&bib)[0].meta.authors.len(), 10);

    // the library's setting, synced through the log and kept on reopening
    let root = tmp().join("lib");
    let lib = open(&root, "mac");
    let added = lib.add_paper(meta, None, None, None).unwrap();
    assert_eq!(lib.bibtex_options(), export::BibtexOptions { max_authors: 15, shown_authors: 10 });
    assert!(lib.export_bibtex(vec![added.id.clone()]).contains("Family10, Given10 and others}"));
    lib.set_bibtex_options(export::BibtexOptions { max_authors: 5, shown_authors: 1 }).unwrap();
    assert!(lib.export_bibtex(vec![added.id.clone()]).contains("author = {Family1, Given1 and others},"));
    let other = open(&root, "iphone");
    assert_eq!(other.bibtex_options(), export::BibtexOptions { max_authors: 5, shown_authors: 1 });
    // a paper's own fields (from an imported .bib) win over the list
    other.set_bib_fields(added.id.clone(), vec![BibField { name: "Author".into(), value: "{Qwen Team}".into() }, BibField { name: "type".into(), value: "Technical Report".into() }]).unwrap();
    let own = other.export_bibtex(vec![added.id.clone()]);
    assert!(own.contains("  author = {{Qwen Team}},\n") && own.contains("  type = {Technical Report},\n}"), "{own}");
    other.set_bib_fields(added.id.clone(), vec![]).unwrap();
    assert!(other.bib_fields(added.id.clone()).is_empty());
}

// ---- big reading views, chapter by chapter (epub::reading_parts) ----

/// A book's unpacked sections in a folder, as `epub::open` reads them: `secs` are (file, body).
fn sample_book(secs: &[(&str, &str)]) -> epub::EpubBook {
    let dir = tmp();
    let text = dir.join("EPUB/text");
    std::fs::create_dir_all(&text).unwrap();
    std::fs::create_dir_all(dir.join("EPUB/images")).unwrap();
    // a PNG's header (its size is all that is read): 1082 × 821
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    png.extend_from_slice(&[0, 0, 4, 0x3a, 0, 0, 3, 0x35]);
    std::fs::write(dir.join("EPUB/images/p1-eq1.png"), &png).unwrap();
    let chapters: Vec<epub::EpubChapter> = secs
        .iter()
        .map(|(name, body)| {
            let p = text.join(name);
            let doc = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE html>\n<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><meta charset=\"UTF-8\"/><title>{name}</title><link rel=\"stylesheet\" href=\"../css/style.css\"/></head>\n<body>{body}</body>\n</html>\n");
            std::fs::write(&p, doc).unwrap();
            epub::EpubChapter { title: String::new(), path: p.to_string_lossy().into() }
        })
        .collect();
    let combined = epub::combine(&chapters).unwrap();
    epub::EpubBook { dir: dir.to_string_lossy().into(), combined, chapters, toc: vec![] }
}

fn utf16(s: &str) -> Vec<u16> { s.encode_utf16().collect() }

#[test]
fn reading_parts_are_slices_of_the_continuous_view() {
    let words = |n: usize, w: &str| vec![w; n].join(" ");
    let long = words(2600, "word");
    let book = sample_book(&[
        ("cover.xhtml", "<img src=\"../images/cover.png\"/>"),
        ("title.xhtml", "<h1 class=\"title\">A Book</h1><p>By someone &amp; another</p>"),
        ("ch01.xhtml", &format!("<section><h1 id=\"s1\">1 Start</h1><p>{long} see <a href=\"ch03.xhtml#s3\">chapter 3</a> and <a href=\"ch01.xhtml#s1\">here</a>.</p></section>")),
        ("ch02.xhtml", &format!("<section><h1 id=\"s2\">2 Math 𝑥</h1><p>Non-BMP 𝑥 and é &#8212; {long}</p><img class=\"equation\" src=\"../images/p1-eq1.png\" style=\"width: 3em\"/></section>")),
        ("ch03.xhtml", &format!("<section><h1 id=\"s3\">3 More</h1><p>{long} (Smith, 2019)</p><!-- a comment --><p>x<em>y</em>z</p></section>")),
        ("ch04.xhtml", "<section><h1 id=\"s4\">Bibliography</h1><ol><li>Smith, J. (2019). A paper. 12</li></ol></section>"),
    ]);

    // small: not chaptered (but parts can be made)
    assert!(!epub::reading_parts(&book, false).unwrap().chaptered);
    let r = epub::reading_parts(&book, true).unwrap();
    // the title page shares a part with what follows (it's short); after a long chapter a new part
    let secs: Vec<Vec<u32>> = r.parts.iter().map(|p| p.sections.clone()).collect();
    assert_eq!(secs, vec![vec![1, 2], vec![3], vec![4], vec![5]], "{secs:?}");
    assert_eq!(r.bibliography, Some(3));
    assert_eq!(r.parts[0].title, "A Book");

    // every part's text is the continuous view's text from `start`, as the page's DOM has it
    let combined = utf16(&highlight::dom_text(&std::fs::read_to_string(&book.combined).unwrap()));
    for p in &r.parts {
        let file = std::fs::read_to_string(&p.path).unwrap();
        let t = utf16(&highlight::dom_text(&file));
        assert_eq!(t, utf16(&p.text));
        assert_eq!(t.len() as u64, p.length);
        let s = p.start as usize;
        assert_eq!(&combined[s..s + t.len()], &t[..], "part {}", p.path);
        assert!(file.contains(&format!("<meta name=\"lunta-text-base\" content=\"{}\"/>", p.start)));
    }
    let last = r.parts.last().unwrap();
    assert_eq!((last.start + last.length) as usize, combined.len());
    // a passage found in a part is at start + its offset in the whole view
    let q = utf16("Non-BMP 𝑥 and é");
    let local = r.parts[1].text.encode_utf16().collect::<Vec<_>>().windows(q.len()).position(|w| w == &q[..]).unwrap();
    let global = combined.windows(q.len()).position(|w| w == &q[..]).unwrap();
    assert_eq!(r.parts[1].start as usize + local, global);

    // links: into another part go to its file, within the part stay in the page
    let p0 = std::fs::read_to_string(&r.parts[0].path).unwrap();
    assert!(p0.contains("href=\"lunta-part-2.xhtml#s3\"") && p0.contains("href=\"#s1\""), "{p0}");
    // the way on: an empty link (no text) to the next part, labelled by CSS; none before the first
    assert!(p0.contains("<a class=\"lunta-part-nav lunta-next\" href=\"lunta-part-1.xhtml\" data-t=\"Next: 2 Math 𝑥\"></a>"));
    assert!(!p0.contains("lunta-prev"));
    let p1 = std::fs::read_to_string(&r.parts[1].path).unwrap();
    assert!(p1.contains("lunta-prev\" href=\"lunta-part-0.xhtml\""));
    // images: lazy, decoded off the main thread, with their size so the page keeps its layout
    assert!(p1.contains("src=\"../images/p1-eq1.png\" style=\"width: 3em\" loading=\"lazy\" decoding=\"async\" width=\"1082\" height=\"821\"/>"), "{p1}");
    let all = std::fs::read_to_string(&book.combined).unwrap();
    assert!(all.contains("loading=\"lazy\" decoding=\"async\" width=\"1082\" height=\"821\""));
    assert!(!all.contains("cover.png"), "the cover isn't in the reading view");
}

#[test]
fn cross_reference_targets_in_a_part() {
    let keys = epub::xref_keys(concat!(
        "<h1 id=\"s208\">10 Convolutional networks</h1><h2 id=\"s219\">10.4 Downsampling and upsampling</h2>",
        "<h3 id=\"s220\">10.4.1 Downsampling</h3><h3 id=\"s228\">Notes</h3><h3>1D convolution</h3>",
        "<h1 id=\"s655\">C Probability</h1><h3>C.5.2 Kullback-Leibler divergence</h3><h2>A brief history</h2>",
        "<h1>Chapter 3: Methods</h1><h2>Appendix B Proofs</h2><h2>Supplementary Note S2 Data</h2><h2>2. Results</h2>",
        "<p><strong>Problem 2.1</strong> To walk “downhill”…</p><p>See <strong>Problem 2.2</strong> later.</p>",
        "<table><caption>Table 3: Results</caption></table><figure><figcaption>Supplementary Table 1. More</figcaption></figure>",
        "<figure><figcaption><strong>Figure 2.1</strong> Not a table</figcaption></figure>",
        "<span class=\"ltx_tag ltx_tag_equation ltx_align_right\">(2.3)</span>",
    ));
    assert_eq!(
        keys,
        ["10", "10.4", "10.4.1", "C", "C.5.2", "ch:3", "3", "app:B", "B", "note:2", "2", "problem:2.1", "table:3", "table:S1", "eq:2.3"],
        "{keys:?}"
    );
}

#[test]
fn chaptered_parts_know_where_the_books_targets_are() {
    let words = |n: usize, w: &str| vec![w; n].join(" ");
    let long = words(1200, "word");
    let book = sample_book(&[
        ("ch01.xhtml", &format!("<section><h1 id=\"s1\">1 Start</h1><p>{long} as chapter 2 and problem 2.1 show.</p></section>")),
        ("ch02.xhtml", &format!("<section><h1 id=\"s2\">2 More</h1><h2 id=\"s3\">2.1 Detail</h2><p>{long}</p><p><strong>Problem 2.1</strong> Show it.</p></section>")),
    ]);
    let r = epub::reading_parts(&book, true).unwrap();
    assert_eq!(r.parts.len(), 2);
    let want = "<meta name=\"lunta-xrefs\" content=\"{&quot;1&quot;:0,&quot;2&quot;:1,&quot;2.1&quot;:1,&quot;problem:2.1&quot;:1}\"/>";
    for p in &r.parts {
        let file = std::fs::read_to_string(&p.path).unwrap();
        assert!(file.contains(want), "{file}");
        // in the head: no text added to the part
        assert_eq!(highlight::dom_text(&file), p.text);
    }
}

#[test]
fn big_reading_views_are_chaptered() {
    // a textbook (204,000 words, 677 images, 29 chapters): chapter by chapter
    assert!(epub::chaptered(29, 204_000, 677, 50_000_000));
    // many images or many megabytes of them, even with fewer words
    assert!(epub::chaptered(12, 30_000, 160, 8_000_000));
    assert!(epub::chaptered(12, 30_000, 40, 35_000_000));
    // papers, also long reviews with many figures: one page as before
    assert!(!epub::chaptered(9, 15_000, 40, 12_000_000));
    assert!(!epub::chaptered(20, 45_000, 120, 25_000_000));
    // a long text in two or three sections can't be split
    assert!(!epub::chaptered(3, 200_000, 0, 0));
}

#[test]
fn old_continuous_views_are_made_again_with_lazy_images() {
    let book = sample_book(&[("ch01.xhtml", "<p>One <img src=\"../images/a.png\"/></p>")]);
    // a view made before lazy images (no mark): made again
    std::fs::write(&book.combined, "<html><body class=\"continuous\">\n<p>old</p></body></html>").unwrap();
    let again = epub::combine(&book.chapters).unwrap();
    let t = std::fs::read_to_string(again).unwrap();
    assert!(t.contains("data-lunta-view=\"3\"") && t.contains("loading=\"lazy\"") && !t.contains("old"), "{t}");
}

/// A reading view loads nothing from the web (an imported book's images on the web aren't
/// fetched): its policy comes first in <head>, in the continuous page and in every part, and a view
/// made before it (mark 2) is made again.
#[test]
fn reading_views_load_nothing_from_the_web() {
    let book = sample_book(&[
        ("ch01.xhtml", "<p>One <img src=\"https://tracker.example/a.png\"/></p>"),
        ("ch02.xhtml", "<p>Two</p>"),
        ("ch03.xhtml", "<p>Three</p>"),
        ("ch04.xhtml", "<p>Four</p>"),
    ]);
    let meta = format!("<meta http-equiv=\"Content-Security-Policy\" content=\"{}\"/>", epub::NO_REMOTE);
    let t = std::fs::read_to_string(&book.combined).unwrap();
    assert!(t.contains(&format!("<head>{meta}<meta charset=")), "{t}");
    for d in ["img-src 'self' data: blob:", "media-src 'self'", "font-src 'self'", "style-src 'self' 'unsafe-inline'", "frame-src 'none'"] {
        assert!(epub::NO_REMOTE.contains(d), "{d}");
    }
    assert!(!epub::NO_REMOTE.contains("script-src"), "scripts are each reader's own policy");
    // the page's text is unchanged (highlights and positions)
    assert!(crate::highlight::dom_text(&t).contains("One"));
    for part in epub::reading_parts(&book, true).unwrap().parts {
        let p = std::fs::read_to_string(&part.path).unwrap();
        assert!(p.contains(&format!("<head>{meta}")), "{p}");
    }
    // a view of 1.4.3's (mark 2): made again, with the policy
    std::fs::write(&book.combined, "<html><head></head><body class=\"continuous\" data-lunta-view=\"2\">\n<p>old</p></body></html>").unwrap();
    let again = std::fs::read_to_string(epub::combine(&book.chapters).unwrap()).unwrap();
    assert!(again.contains(&meta) && !again.contains("old"), "{again}");
    // heads written in other ways
    assert_eq!(epub::with_no_remote("<html><HEAD lang=\"en\"><title>t</title></HEAD>"), format!("<html><HEAD lang=\"en\">{meta}<title>t</title></HEAD>"));
    assert_eq!(epub::with_no_remote("<html><head/>"), format!("<html><head>{meta}</head>"));
    assert_eq!(epub::with_no_remote("<html xmlns=\"x\"><header>"), format!("<html xmlns=\"x\"><head>{meta}</head><header>"));
}

#[test]
fn image_sizes_from_headers() {
    let d = tmp();
    let gif = d.join("a.gif");
    std::fs::write(&gif, b"GIF89a\x10\x00\x20\x00rest").unwrap();
    assert_eq!(epub::image_size(&gif), Some((16, 32)));
    // JPEG: an APP0 segment, then the frame header
    let jpg = d.join("a.jpg");
    let mut j = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x04, 0x00, 0x00];
    j.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x11, 0x08, 0x01, 0x2C, 0x02, 0x58, 0x03]);
    j.extend_from_slice(&[0; 20]);
    std::fs::write(&jpg, &j).unwrap();
    assert_eq!(epub::image_size(&jpg), Some((600, 300)));
    let txt = d.join("a.txt");
    std::fs::write(&txt, b"not an image").unwrap();
    assert_eq!(epub::image_size(&txt), None);
}

#[test]
fn a_real_book_reads_chapter_by_chapter() {
    // LUNTA_TEST_BOOK_EPUB=/path/to/understanding-deep-learning.epub cargo test a_real_book
    let Ok(path) = std::env::var("LUNTA_TEST_BOOK_EPUB") else { return };
    let root = tmp().join("lib");
    let lib = open(&root, "mac");
    let p = lib.add_paper(PaperMeta { title: "Book".into(), ..Default::default() }, None, Some(std::fs::read(&path).unwrap()), None).unwrap();
    let book = lib.open_epub(p.id.clone()).unwrap();
    let t0 = std::time::Instant::now();
    let r = lib.reading_parts(p.id.clone()).unwrap();
    eprintln!("{} parts, {} words, {} images, {} MB of images, {:?} (bibliography {:?})", r.parts.len(), r.words, r.images, r.image_bytes / 1_000_000, t0.elapsed(), r.bibliography);
    for x in &r.parts { eprintln!("  {:>7} {:>6} words {:>4} images  {}", x.start, x.words, x.images, x.title); }
    assert!(r.chaptered);
    let combined = utf16(&highlight::dom_text(&std::fs::read_to_string(&book.combined).unwrap()));
    for x in &r.parts {
        let t = utf16(&x.text);
        assert_eq!(&combined[x.start as usize..x.start as usize + t.len()], &t[..]);
    }
}


#[test]
fn built_in_styles_and_bibtex_write_names_and_journals_as_journals_do() {
    // as Crossref and PubMed give them: a particle, a stray full stop, PubMed's journal name
    let art = keyed_paper(
        PaperMeta {
            title: "A title".into(),
            authors: vec!["Gioele La Manno".into(), "Velthoven, Cindy T. J. van".into(), "Warren J. Leonard.".into()],
            date: "2013".into(),
            journal: "Nature methods".into(),
            volume: "10".into(),
            pages: "857-860".into(),
            doi: "10.1038/nmeth.2563".into(),
            work_type: "journal-article".into(),
            ..Default::default()
        },
        "art",
    );
    for (style, want) in [
        (CitationStyle::Apa, "La Manno, G., van Velthoven, C. T. J., & Leonard, W. J. (2013). A title. *Nature Methods*, *10*, 857–860. https://doi.org/10.1038/nmeth.2563"),
        (CitationStyle::Nature, "La Manno, G., van Velthoven, C. T. J. & Leonard, W. J. A title. *Nature Methods* **10**, 857–860 (2013)."),
        // the styles that abbreviate journals: Vancouver and AMA as NLM (no full stops), Cell in
        // ISO 4 form (with them)
        (CitationStyle::Vancouver, "La Manno G, van Velthoven CTJ, Leonard WJ. A title. Nat Methods. 2013;10:857-860. doi:10.1038/nmeth.2563"),
        (CitationStyle::Ama, "La Manno G, van Velthoven CTJ, Leonard WJ. A title. *Nat Methods*. 2013;10:857-860. doi:10.1038/nmeth.2563"),
        (CitationStyle::Cell, "La Manno, G., van Velthoven, C.T.J., and Leonard, W.J. (2013). A title. Nat. Methods *10*, 857–860. https://doi.org/10.1038/nmeth.2563."),
    ] {
        assert_eq!(export::citation(&art, style), want, "{}", style.name());
    }
    let pnas = keyed_paper(PaperMeta { journal: "Proceedings of the National Academy of Sciences".into(), ..art.meta.clone() }, "pnas");
    for (style, journal) in [
        (CitationStyle::Vancouver, " Proc Natl Acad Sci U S A. 2013;"),
        (CitationStyle::Ama, " *Proc Natl Acad Sci U S A*. 2013;"),
        (CitationStyle::Cell, " Proc. Natl. Acad. Sci. USA *10*,"),
    ] {
        let c = export::citation(&pnas, style);
        assert!(c.contains(journal), "{}: {c}", style.name());
    }
    let bib = export::bibtex(&[art]);
    assert!(bib.contains("author = {La Manno, Gioele and van Velthoven, Cindy T. J. and Leonard, Warren J.}"), "{bib}");
    assert!(bib.contains("journal = {Nature Methods}"), "{bib}");
    assert_eq!(family_name("Warren J. Leonard.".into()), "Leonard");
    assert_eq!(family_name("Velthoven, Cindy T. J. van".into()), "van Velthoven");
}

#[test]
fn theses_books_reports_datasets_standards_and_preprints_in_every_built_in_style() {
    let base = PaperMeta { authors: vec!["Christoffer Mattsson Langseth".into()], ..Default::default() };
    let title = "Cells in Time and Space: Beyond comprehensive cellular atlases towards a deeper understanding of disease";
    let url = "https://urn.kb.se/resolve?urn=urn:nbn:se:su:diva-237615";
    let thesis = cited_paper("t", PaperMeta {
        work_type: "dissertation".into(),
        publisher: "Stockholm University".into(),
        url: url.into(),
        date: "2025-03".into(),
        title: title.into(),
        ..base.clone()
    });
    for (style, want) in [
        (CitationStyle::Apa, format!("Langseth, C. M. (2025). *{title}* [Doctoral dissertation, Stockholm University]. {url}")),
        (CitationStyle::Harvard, format!("Langseth, C.M. (2025) *{title}*. PhD thesis. Stockholm University. Available at: {url}.")),
        (CitationStyle::Chicago, format!("Langseth, Christoffer Mattsson. 2025. “{title}.” PhD diss., Stockholm University. {url}.")),
        (CitationStyle::Mla, format!("Langseth, Christoffer Mattsson. *{title}*. 2025. Stockholm University, PhD dissertation. urn.kb.se/resolve?urn=urn:nbn:se:su:diva-237615.")),
        (CitationStyle::Cell, format!("Langseth, C.M. (2025). {title}. PhD thesis (Stockholm University). {url}.")),
        (CitationStyle::Vancouver, format!("Langseth CM. {title} [dissertation]. Stockholm University; 2025. Available from: {url}")),
        (CitationStyle::Nature, format!("Langseth, C. M. *{title}*. PhD thesis, Stockholm Univ. (2025).")),
        (CitationStyle::Ieee, format!("C. M. Langseth, “{title},” Ph.D. dissertation, Stockholm University, 2025. [Online]. Available: {url}")),
        (CitationStyle::Ama, format!("Langseth CM. *{title}*. Dissertation. Stockholm University; 2025. {url}")),
        (CitationStyle::Science, "C. M. Langseth, thesis, Stockholm University (2025).".to_string()),
        (CitationStyle::Pnas, format!("C. M. Langseth, {title}. PhD thesis, Stockholm University (2025).")),
        (CitationStyle::Acs, format!("Langseth, C. M. {title}. Ph.D. Dissertation, Stockholm University, 2025. {url}.")),
    ] {
        assert_eq!(export::citation(&thesis, style), want, "{}", style.name());
    }
    // a master's thesis is named so
    let ms = cited_paper("m", PaperMeta { work_type: "mastersthesis".into(), ..thesis.meta.clone() });
    assert!(export::citation(&ms, CitationStyle::Apa).contains("[Master’s thesis, Stockholm University]"));
    assert!(export::citation(&ms, CitationStyle::Ieee).contains("M.S. thesis, Stockholm University"));

    let book = cited_paper("b", PaperMeta { work_type: "book".into(), publisher: "Springer".into(), date: "2020".into(), title: "Spatial Omics".into(), doi: "10.1007/x".into(), ..base.clone() });
    assert_eq!(export::citation(&book, CitationStyle::Apa), "Langseth, C. M. (2020). *Spatial Omics*. Springer. https://doi.org/10.1007/x");
    assert_eq!(export::citation(&book, CitationStyle::Cell), "Langseth, C.M. (2020). Spatial Omics (Springer). https://doi.org/10.1007/x.");
    assert_eq!(export::citation(&book, CitationStyle::Nature), "Langseth, C. M. *Spatial Omics* (Springer, 2020).");
    assert_eq!(export::citation(&book, CitationStyle::Vancouver), "Langseth CM. Spatial Omics. Springer; 2020. doi:10.1007/x");

    let report = cited_paper("r", PaperMeta {
        work_type: "report".into(),
        publisher: "World Health Organization".into(),
        issue: "WHO/2021.1".into(),
        date: "2021".into(),
        title: "A Report on Things".into(),
        url: "https://example.org/report".into(),
        ..base.clone()
    });
    assert_eq!(export::citation(&report, CitationStyle::Apa), "Langseth, C. M. (2021). *A Report on Things* (Report No. WHO/2021.1). World Health Organization. https://example.org/report");
    assert_eq!(export::citation(&report, CitationStyle::Ieee), "C. M. Langseth, “A Report on Things,” World Health Organization, Tech. Rep. WHO/2021.1, 2021. [Online]. Available: https://example.org/report");

    let data = cited_paper("d", PaperMeta { work_type: "dataset".into(), publisher: "Zenodo".into(), date: "2023".into(), title: "In situ sequencing data".into(), doi: "10.5281/zenodo.123".into(), ..base.clone() });
    assert_eq!(export::citation(&data, CitationStyle::Apa), "Langseth, C. M. (2023). *In situ sequencing data* [Data set]. Zenodo. https://doi.org/10.5281/zenodo.123");
    assert_eq!(export::citation(&data, CitationStyle::Nature), "Langseth, C. M. In situ sequencing data. *Zenodo* https://doi.org/10.5281/zenodo.123 (2023).");

    // an organization as author stays whole
    let std_ = cited_paper("s", PaperMeta {
        work_type: "standard".into(),
        authors: vec!["International Organization for Standardization".into()],
        publisher: "ISO".into(),
        issue: "ISO 9001:2015".into(),
        date: "2015".into(),
        title: "Quality management systems".into(),
        ..Default::default()
    });
    assert_eq!(export::citation(&std_, CitationStyle::Apa), "International Organization for Standardization. (2015). *Quality management systems* (ISO 9001:2015). ISO.");

    let pre = cited_paper("p", PaperMeta { work_type: "posted-content".into(), journal: "bioRxiv".into(), date: "2020-07-02".into(), title: "A preprint".into(), doi: "10.1101/2020.07.02.184051".into(), ..base.clone() });
    assert_eq!(export::citation(&pre, CitationStyle::Apa), "Langseth, C. M. (2020). *A preprint* [Preprint]. bioRxiv. https://doi.org/10.1101/2020.07.02.184051");
    assert_eq!(export::citation(&pre, CitationStyle::Cell), "Langseth, C.M. (2020). A preprint. Preprint at bioRxiv, https://doi.org/10.1101/2020.07.02.184051.");
    assert_eq!(export::citation(&pre, CitationStyle::Nature), "Langseth, C. M. A preprint. Preprint at https://doi.org/10.1101/2020.07.02.184051 (2020).");
    assert_eq!(export::citation(&pre, CitationStyle::Ama), "Langseth CM. A preprint. *bioRxiv*. Preprint posted online July 2, 2020. doi:10.1101/2020.07.02.184051");
    // an arXiv paper without DOI: its abstract page
    let arxiv = cited_paper("a", PaperMeta { work_type: "posted-content".into(), arxiv: "1706.03762".into(), date: "2017".into(), title: "Attention Is All You Need".into(), ..base.clone() });
    assert_eq!(export::citation(&arxiv, CitationStyle::Ieee), "C. M. Langseth, “Attention Is All You Need,” 2017, *arXiv:1706.03762*. [Online]. Available: https://arxiv.org/abs/1706.03762");
    assert_eq!(export::citation(&arxiv, CitationStyle::Harvard), "Langseth, C.M. (2017) ‘Attention Is All You Need’, *arXiv* [Preprint]. Available at: https://arxiv.org/abs/1706.03762.");

    // an article without DOI: its address, where the style gives links
    let art = cited_paper("x", PaperMeta { journal: "Some Journal".into(), volume: "3".into(), pages: "1-5".into(), date: "2019".into(), title: "An article".into(), url: "https://example.org/a".into(), ..base.clone() });
    assert_eq!(export::citation(&art, CitationStyle::Apa), "Langseth, C. M. (2019). An article. *Some Journal*, *3*, 1–5. https://example.org/a");
    assert_eq!(export::citation(&art, CitationStyle::Vancouver), "Langseth CM. An article. Some Journal. 2019;3:1-5. Available from: https://example.org/a");
    assert_eq!(export::citation(&art, CitationStyle::Nature), "Langseth, C. M. An article. *Some Journal* **3**, 1–5 (2019).");
}

#[test]
fn a_question_title_no_authors_and_an_article_number() {
    let mut meta = sample();
    meta.title = "Is the oligodendrocyte a stem cell?".into();
    let p = Paper { id: "x".into(), meta, added: 0, modified: 0, has_pdf: false, has_epub: false, has_audio: false, read: false, starred: false, must_read: false, collections: vec![], tags: vec![], annotation_count: 0, cite_key: String::new(), keep_from_ai: false, no_lookups: false };
    // no full stop after the question mark, in any style
    for s in CitationStyle::ALL {
        let c = export::citation(&p, s);
        assert!(!c.contains("?.") && !c.contains("?*.") && c.contains("stem cell?"), "{}: {c}", s.name());
    }
    assert!(export::citation(&p, CitationStyle::Chicago).contains("2024. “Is the oligodendrocyte a stem cell?” *Cell* 187"));
    assert!(export::citation(&p, CitationStyle::Apa).contains("(2024). Is the oligodendrocyte a stem cell? *Cell*, *187*(8)"));
    // no authors: the title in their place, nothing in front of it
    let mut q = p.clone();
    q.meta.authors = vec![];
    for s in CitationStyle::ALL {
        let c = export::citation(&q, s);
        assert!(c.starts_with("Is the") || c.starts_with("‘Is the") || c.starts_with("“Is the"), "{}: {c}", s.name());
    }
    assert!(export::citation(&q, CitationStyle::Apa).starts_with("Is the oligodendrocyte a stem cell? (2024). *Cell*"));
    assert!(export::citation(&q, CitationStyle::Harvard).starts_with("‘Is the oligodendrocyte a stem cell?’ (2024), *Cell*"));
    // an article number is no page range
    let mut e = p.clone();
    e.meta.pages = "e12345".into();
    assert!(export::citation(&e, CitationStyle::Harvard).contains("187(8), e12345."));
    assert!(export::citation(&e, CitationStyle::Mla).contains("2024, e12345,"));
    assert!(export::citation(&e, CitationStyle::Ieee).contains("no. 8, Art. no. e12345, 2024"));
    e.meta.pages = "17".into();
    assert!(export::citation(&e, CitationStyle::Harvard).contains("187(8), p. 17."));
}

#[test]
fn a_paper_is_added_at_once_and_its_details_come_after() {
    let lib = open(&tmp().join("lib"), "mac");
    // by its DOI, as typed: in the library at once (no network), titled by the input
    let t = std::time::Instant::now();
    let s = lib.start_add("https://doi.org/10.1016/j.cell.2024.02.030".into(), None).unwrap().unwrap();
    assert!(t.elapsed().as_millis() < 200, "start_add took {:?}", t.elapsed());
    assert!(!s.existing);
    assert_eq!(s.paper.meta.doi, "10.1016/j.cell.2024.02.030");
    assert_eq!(s.paper.meta.title, "https://doi.org/10.1016/j.cell.2024.02.030");
    assert_eq!(s.paper.meta.url, "https://doi.org/10.1016/j.cell.2024.02.030");
    // asked again (any of its forms): the same paper, nothing added
    let again = lib.start_add("doi:10.1016/J.CELL.2024.02.030".into(), None).unwrap().unwrap();
    assert!(again.existing);
    assert_eq!(again.paper.id, s.paper.id);
    assert_eq!(lib.find_by_input("10.1016/j.cell.2024.02.030".into()).unwrap().id, s.paper.id);
    assert_eq!(lib.full_papers(PaperFilter::default(), SortKey::Added).len(), 1);
    // the details looked up replace the input as its title; what they lack stays
    let id = lib.fill_in(s.paper.id.clone(), sample()).unwrap();
    assert_eq!(id, s.paper.id);
    let p = lib.paper(id.clone()).unwrap();
    assert_eq!(p.meta.title, sample().title);
    assert_eq!(p.meta.url, "https://doi.org/10.1016/j.cell.2024.02.030");
    assert!(!p.cite_key.is_empty());

    // a search result's details over the input; the lookup's over those, theirs where it has none
    let hit = PaperMeta { title: "Attention Is All You Need".into(), authors: vec!["Ashish Vaswani".into()], abstract_text: "The dominant…".into(), arxiv: "1706.03762".into(), ..Default::default() };
    let s = lib.start_add("arXiv:1706.03762".into(), Some(hit)).unwrap().unwrap();
    assert_eq!(s.paper.meta.title, "Attention Is All You Need");
    assert_eq!(s.paper.meta.arxiv, "1706.03762");
    lib.fill_in(s.paper.id.clone(), PaperMeta { title: "Attention is all you need".into(), doi: "10.48550/arXiv.1706.03762".into(), arxiv: "1706.03762".into(), ..Default::default() }).unwrap();
    let p = lib.paper(s.paper.id.clone()).unwrap();
    assert_eq!(p.meta.title, "Attention is all you need");
    assert_eq!(p.meta.abstract_text, "The dominant…");
    assert_eq!(p.meta.authors, vec!["Ashish Vaswani".to_string()]);

    // a title: in at once as typed, its paper found by it after (`finish_add`)
    let t = lib.start_add("  cellular architecture of lesions ".into(), None).unwrap().unwrap();
    assert!(!t.existing);
    assert_eq!(t.paper.meta.title, "cellular architecture of lesions");
    assert!(t.paper.meta.doi.is_empty() && t.paper.meta.url.is_empty());
    assert!(lib.start_add("  ".into(), None).unwrap().is_none());
    assert!(placeholder_meta("cellular architecture of lesions".into()).is_none());
    assert_eq!(placeholder_meta("PMID: 31597960".into()).unwrap().pmid, "31597960");
    assert_eq!(placeholder_meta("PMC4718556".into()).unwrap().pmcid, "PMC4718556");
}

#[test]
fn a_paper_added_by_another_id_joins_the_one_there() {
    let lib = open(&tmp().join("lib"), "mac");
    let there = lib.add_paper(sample(), None, None, None).unwrap().id;
    // added by its PubMed ID (not known by it): the lookup finds the DOI of the one there
    let s = lib.start_add("PMID: 38490180".into(), None).unwrap().unwrap();
    assert!(!s.existing);
    lib.set_must_read(s.paper.id.clone(), true).unwrap();
    lib.set_tag(s.paper.id.clone(), "lesions".into(), true).unwrap();
    let id = lib.fill_in(s.paper.id.clone(), PaperMeta { pmid: "38490180".into(), ..sample() }).unwrap();
    assert_eq!(id, there);
    assert!(lib.paper(s.paper.id).is_none());
    let p = lib.paper(there).unwrap();
    assert_eq!(p.meta.pmid, "38490180");
    assert!(p.must_read);
    assert_eq!(p.tags, vec!["lesions".to_string()]);
    assert_eq!(lib.full_papers(PaperFilter::default(), SortKey::Added).len(), 1);
}

#[test]
fn a_web_page_is_added_at_once_by_its_address() {
    let lib = open(&tmp().join("lib"), "mac");
    let s = lib.start_add("https://www.example.com/blog/a%20post/?utm_source=x#top".into(), None).unwrap().unwrap();
    assert!(!s.existing);
    assert_eq!(s.paper.meta.title, "example.com/blog/a post");
    assert_eq!(s.paper.meta.url, "https://www.example.com/blog/a%20post/?utm_source=x#top");
    assert!(crate::worktype::is_web(&s.paper.meta.work_type));
    assert_eq!(lib.pending_add(s.paper.id.clone()).unwrap().input, "https://www.example.com/blog/a%20post/?utm_source=x#top");
    // the same page again: that one
    let again = lib.start_add("https://www.example.com/blog/a%20post/?utm_source=x#top".into(), None).unwrap().unwrap();
    assert!(again.existing);
    assert_eq!(again.paper.id, s.paper.id);
    assert_eq!(crate::web_placeholder_title("https://example.org:8443/"), "example.org");
    assert_eq!(crate::web_placeholder_title("http://blog.example.org/2024/05/notes"), "blog.example.org/2024/05/notes");
}

/// One device's op, written as it would have (its log in ops/).
fn write_op(root: &std::path::Path, device: &str, at: i64, kind: crate::store::OpKind) {
    use std::io::Write;
    let op = crate::store::Op { at, device: device.into(), kind };
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(root.join("ops").join(format!("{device}.jsonl"))).unwrap();
    writeln!(f, "{}", serde_json::to_string(&op).unwrap()).unwrap();
}

#[test]
fn an_add_cut_short_goes_on_where_it_was_started() {
    let root = tmp().join("lib");
    let id = {
        let lib = open(&root, "mac");
        let s = lib.start_add("10.1016/j.cell.2024.02.030".into(), None).unwrap().unwrap();
        let a = lib.pending_add(s.paper.id.clone()).unwrap();
        assert_eq!((a.input.as_str(), a.device.as_str(), a.problem.as_str()), ("10.1016/j.cell.2024.02.030", "mac", ""));
        // the app closed before it was done
        s.paper.id
    };
    // opened again on the device that started it: it goes on
    let lib = open(&root, "mac");
    assert_eq!(lib.adds_to_resume(), vec![AddToResume { paper_id: id.clone(), input: "10.1016/j.cell.2024.02.030".into() }]);
    // not while it is going on in this process
    assert!(lib.claim_add(&id));
    assert!(!lib.claim_add(&id));
    assert!(lib.adds_to_resume().is_empty());
    lib.release_add(&id);
    // another device leaves it to the one that started it (which may be at it now)
    let phone = open(&root, "phone");
    assert!(phone.adds_to_resume().is_empty());
    // done: the mark goes, nothing to go on with anywhere
    lib.add_done(id.clone(), None).unwrap();
    assert!(lib.pending_add(id.clone()).is_none());
    assert!(lib.adds_to_resume().is_empty());

    // one the iPad started 11 minutes ago and never finished: taken over by the next device to open
    let then = model::now_ms() - 11 * 60 * 1000;
    let pid = "ipad-paper".to_string();
    let meta = PaperMeta { title: "PMID: 38490180".into(), pmid: "38490180".into(), ..Default::default() };
    write_op(&root, "ipad", then, crate::store::OpKind::AddPaper { paper: pid.clone(), meta });
    write_op(&root, "ipad", then, crate::store::OpKind::SetAdding { paper: pid.clone(), adding: Some(PendingAdd { input: "PMID: 38490180".into(), ..Default::default() }) });
    let fresh = open(&root, "phone");
    assert_eq!(fresh.pending_add(pid.clone()).unwrap().device, "ipad");
    drop(fresh);
    let phone = open(&root, "phone");
    assert_eq!(phone.adds_to_resume(), vec![AddToResume { paper_id: pid.clone(), input: "PMID: 38490180".into() }]);
    // taken: the Mac, opened after, leaves it to the phone
    assert_eq!(phone.pending_add(pid.clone()).unwrap().device, "phone");
    let mac = open(&root, "mac");
    assert!(mac.adds_to_resume().is_empty());
}

#[test]
fn details_not_found_stay_with_retry_after_a_relaunch() {
    let root = tmp().join("lib");
    let id = {
        let lib = open(&root, "mac");
        let s = lib.start_add("10.9999/not-a-real-doi".into(), None).unwrap().unwrap();
        lib.add_done(s.paper.id.clone(), Some("Couldn’t find the details of “10.9999/not-a-real-doi”.".into())).unwrap();
        s.paper.id
    };
    let lib = open(&root, "mac");
    let a = lib.pending_add(id.clone()).unwrap();
    assert_eq!(a.input, "10.9999/not-a-real-doi");
    assert_eq!(a.problem, "Couldn’t find the details of “10.9999/not-a-real-doi”.");
    assert_eq!(lib.add_problems().get(&id).map(String::as_str), Some(a.problem.as_str()));
    // it waits for Retry: not taken up by itself
    assert!(lib.adds_to_resume().is_empty());
    // on another device too
    assert!(open(&root, "phone").add_problems().contains_key(&id));
    // Retry: being added again, the problem gone
    lib.set_adding(id.clone(), a.input).unwrap();
    assert!(lib.add_problems().is_empty());
    assert_eq!(lib.adds_to_resume().len(), 1);
    // a paper that isn't being added gets no mark when an add of it is done
    let other = lib.add_paper(sample(), None, None, None).unwrap().id;
    lib.add_done(other.clone(), None).unwrap();
    assert!(lib.pending_add(other).is_none());
}

#[test]
fn a_page_s_details_are_cleaned_when_saved_from_it() {
    let m = clean_page_meta(PaperMeta {
        title: " A <i>Drosophila</i> atlas ".into(),
        authors: vec![" Ada Lovelace ".into(), "".into()],
        journal: "bioRxiv".into(),
        date: "2022 Jan 12".into(),
        abstract_text: "<p>We map <b>every</b> cell &amp; its state (P<0.001).</p>\n<p>Second paragraph.</p>".into(),
        url: " https://www.biorxiv.org/content/10.1101/2021.06.04.447052v1 ".into(),
        ..Default::default()
    });
    assert_eq!(m.title, "A Drosophila atlas");
    assert_eq!(m.authors, vec!["Ada Lovelace".to_string()]);
    assert_eq!(m.date, "2022-01-12");
    assert_eq!(m.abstract_text, "We map every cell & its state (P<0.001). Second paragraph.");
    assert_eq!(m.url, "https://www.biorxiv.org/content/10.1101/2021.06.04.447052v1");
    assert_eq!(clean_page_meta(PaperMeta { date: "&lt;p&gt;".into(), abstract_text: "&lt;p&gt;Escaped&lt;/p&gt;".into(), ..Default::default() }).abstract_text, "Escaped");
    assert_eq!(clean_page_meta(PaperMeta { date: "soon".into(), ..Default::default() }).date, "");
}

#[test]
fn explain_sends_only_after_the_paper_check_and_saves_the_selection() {
    let lib = open(&tmp().join("lib"), "pc");
    let p = lib.add_paper(sample(), None, Some(tiny_epub()), None).unwrap();
    let a = lib.anchor_highlight(p.id.clone(), "Before imaging, the cells were washed twice.".into(), None).unwrap();
    let model = cloud_model::CloudModel { provider: "claude".into(), api_key: "test-key".into(), ..Default::default() };
    let explain = |send: fn(ureq::http::Request<String>) -> Result<(u16, String)>| {
        lib.explain_passage_with(p.id.clone(), a.quote.clone(), a.position.parse().unwrap(), a.prefix.clone(), a.suffix.clone(),
            "clinician".into(), "x^2".into(), model.clone(), send)
    };
    lib.set_keep_from_ai(p.id.clone(), true).unwrap();
    assert_eq!(explain(|_| panic!("sent a kept-away paper")).unwrap_err().to_string(), kept_from_ai_message());
    lib.set_keep_from_ai(p.id.clone(), false).unwrap();
    assert!(explain(|_| Ok((200, "{}".into()))).is_err());
    assert!(lib.annotations(p.id.clone()).is_empty());
    let saved = explain(|r| {
        let body: serde_json::Value = serde_json::from_str(r.body()).unwrap();
        assert!(body["system"].as_str().unwrap().contains("clinician"));
        let prompt = body["messages"][0]["content"].as_str().unwrap();
        assert!(prompt.contains("[[Before imaging, the cells were washed twice.]] Results are"));
        assert!(prompt.contains("x^2"));
        Ok((200, r#"{"content":[{"type":"text","text":" The answer. "}]}"#.into()))
    }).unwrap();
    assert_eq!(saved.kind, AnnotationKind::Explanation);
    assert_eq!(saved.color, "Claude Opus 5.6");
    assert_eq!(saved.location, "epub");
    assert_eq!(saved.paper_id, p.id);
    assert_eq!(saved.position, a.position);
    assert_eq!(saved.quote, a.quote);
    assert_eq!(saved.prefix, a.prefix);
    assert_eq!(saved.suffix, a.suffix);
    assert_eq!(saved.note, "The answer.");
    assert_eq!(lib.annotation(saved.id.clone()).unwrap(), saved);
}

#[test]
fn an_explanation_stays_one_and_is_exported_marked_as_a_models() {
    let root = tmp().join("lib");
    let lib = open(&root, "mac");
    let p = lib.add_paper(sample(), None, Some(tiny_epub()), None).unwrap();
    let mut a = lib.anchor_highlight(p.id.clone(), "Before imaging, the cells were washed twice.".into(), None).unwrap();
    a.kind = AnnotationKind::Explanation;
    a.color = "Apple Intelligence".into();
    a.note = "Washing removes the medium.".into();
    let saved = lib.save_annotation(a).unwrap();
    // the model is given the passage with its surroundings
    let start: u64 = saved.position.parse().unwrap();
    let prompt = lib.explanation_prompt(p.id.clone(), saved.quote.clone(), start, "".into(), "".into()).unwrap();
    assert!(prompt.prompt.contains("[[Before imaging, the cells were washed twice.]] Results are"), "{}", prompt.prompt);
    // an editor that sets the kind from the note (a highlight's editor) keeps it an explanation
    let mut edited = saved.clone();
    edited.kind = AnnotationKind::Note;
    edited.color = "yellow".into();
    edited.note = "Washing removes the old medium.".into();
    let resaved = lib.save_annotation(edited).unwrap();
    assert_eq!(resaved.kind, AnnotationKind::Explanation);
    // and keeps its model, whatever colour the editor gave it
    assert_eq!(resaved.color, "Apple Intelligence");
    // exported under its passage, marked as a model's; or left out when the reader chooses
    lib.add_highlight(p.id.clone(), "Escherichia coli grew & divided within 20 min".into(), None, "".into(), "fast".into()).unwrap();
    let mut opts = comments::CommentsOptions { leave_out_title: false, include_bare: true, group_by_colour: false, letter: false, include_explanations: true };
    let doc = lib.export_comments(p.id.clone(), opts.clone(), vec![]).unwrap();
    assert_eq!(doc.comments, 2, "{}", doc.markdown);
    assert!(doc.markdown.contains("> Before imaging, the cells were washed twice.\n\nExplanation written by Apple Intelligence, a language model:\n\nWashing removes the old medium."), "{}", doc.markdown);
    opts.group_by_colour = true;
    let doc = lib.export_comments(p.id.clone(), opts.clone(), vec![]).unwrap();
    assert!(doc.markdown.contains("## Explanations\n"), "{}", doc.markdown);
    opts.include_explanations = false;
    let doc = lib.export_comments(p.id.clone(), opts, vec![]).unwrap();
    assert_eq!(doc.comments, 1, "{}", doc.markdown);
    assert!(!doc.markdown.contains("Washing"));
}

/// Field search, as in ReadCube Papers (a user's request, issue #1): author:, title:, abstract:, journal:, notes:,
/// text: search one field; year: and tag: filter.
#[test]
fn search_by_field_year_and_tag() {
    assert_eq!(index::fts_query("author:lee spatial"), "authors : \"lee\"* AND \"spatial\"*");
    assert_eq!(index::fts_query("title:\"cell atlas\" Abstract: mouse"), "title : \"cell atlas\" AND abstract : \"mouse\"*");
    assert_eq!(index::fts_query("notes:x journal:cell text:moscot"), "notes : \"x\" AND journal : \"cell\"* AND fulltext : \"moscot\"*");
    let (f, rest) = index::query_filters("tag:\"cell types\" atlas year:2018-2021 TAG:Brain");
    assert_eq!(rest, "atlas");
    assert_eq!(f.years, Some((2018, 2021)));
    assert_eq!(f.tags, vec!["cell types".to_string(), "brain".to_string()]);
    assert_eq!(index::query_filters("year:soon").1, "year:soon", "not a year: left as words");

    let root = tmp().join("lib");
    let lib = open(&root, "mac");
    let a = lib.add_paper(sample(), None, None, None).unwrap();
    let b = lib
        .add_paper(
            PaperMeta {
                title: "Langseth in the title: a spatial atlas".into(),
                authors: vec!["Jane Lee".into()],
                date: "2019-02-01".into(),
                journal: "Nature".into(),
                doi: "10.1038/x-1".into(),
                ..Default::default()
            },
            None,
            None,
            None,
        )
        .unwrap();
    lib.set_tag(b.id.clone(), "Atlas".into(), true).unwrap();
    let ids = |q: &str| lib.search(q.into(), 10).unwrap().into_iter().map(|h| h.paper.id).collect::<Vec<_>>();
    // the word is in both papers; the field picks one
    let mut both = ids("langseth");
    both.sort();
    let mut want = vec![a.id.clone(), b.id.clone()];
    want.sort();
    assert_eq!(both, want);
    assert_eq!(ids("author:langseth"), vec![a.id.clone()]);
    assert_eq!(ids("title:langseth"), vec![b.id.clone()]);
    assert_eq!(ids("journal:nature"), vec![b.id.clone()]);
    assert_eq!(ids("langseth year:2024"), vec![a.id.clone()]);
    assert_eq!(ids("langseth year:2015-2020"), vec![b.id.clone()]);
    assert_eq!(ids("tag:atlas"), vec![b.id.clone()]);
    assert_eq!(ids("year:2024"), vec![a.id.clone()]);
    assert!(ids("tag:atlas year:2024").is_empty());
}

#[test]
fn a_pdf_highlight_keeps_its_page_spans_and_older_ones_read_without() {
    let root = tmp().join("lib");
    let mac = open(&root, "mac");
    let p = mac.add_paper(sample(), Some(b"%PDF-1.7 fake".to_vec()), None, None).unwrap();
    let pdf = |spans: &str| Annotation {
        id: String::new(), paper_id: p.id.clone(), kind: AnnotationKind::Highlight, color: "yellow".into(),
        location: "pdf".into(), position: "120".into(), quote: "the end of one page and the start of the next".into(),
        prefix: String::new(), suffix: String::new(), note: String::new(), created: 0, modified: 0, spans: spans.into(),
    };
    let a = mac.save_annotation(pdf("[[1,3010,22],[2,0,23]]")).unwrap();
    let b = mac.save_annotation(pdf("")).unwrap();
    // another device reads them from the logs as they were saved
    let phone = open(&root, "phone");
    let get = |id: &str| phone.annotations(p.id.clone()).into_iter().find(|x| x.id == id).unwrap();
    assert_eq!(get(&a.id).spans, "[[1,3010,22],[2,0,23]]");
    assert_eq!(get(&b.id).spans, "");
    // no spans: the op is written as before it had them (versions before it read it the same)
    let ops: String = std::fs::read_dir(root.join("ops")).unwrap()
        .map(|e| std::fs::read_to_string(e.unwrap().path()).unwrap()).collect();
    let line = |id: &str| ops.lines().find(|l| l.contains(id)).unwrap().to_string();
    assert!(!line(&b.id).contains("spans"), "{}", line(&b.id));
    assert!(line(&a.id).contains("\"spans\""));
    // an op from a version before it (no spans field) reads as a highlight without them
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64 + 1000;
    let old = format!(r#"{{"at":{at},"device":"old","op":"annotation_upsert","annotation":{{"id":"old-1","paper_id":"{}","kind":"Highlight","color":"green","location":"pdf","position":"7","quote":"made before spans","prefix":"","suffix":"","note":"","created":1,"modified":1}}}}"#, p.id);
    std::fs::write(root.join("ops/old.jsonl"), old + "\n").unwrap();
    assert!(phone.refresh().unwrap());
    assert_eq!(get("old-1").spans, "");
    assert_eq!(get("old-1").quote, "made before spans");
}

#[test]
fn fulltext_index_retries_a_text_it_could_not_read() {
    let root = tmp().join("lib");
    let mac = open(&root, "mac");
    let p = mac.add_paper(sample(), None, None, Some("remyelination by oligodendrocytes".into())).unwrap();
    let path = PathBuf::from(mac.file_path(p.id.clone(), FileKind::Fulltext).unwrap());
    let good = std::fs::read(&path).unwrap();
    // the other device finds the file unreadable (here: not UTF-8, the same length)
    let mut bad = good.clone();
    bad[0] = 0xff;
    std::fs::write(&path, &bad).unwrap();
    let phone = open(&root, "phone");
    assert_eq!(phone.index_fulltext(50).unwrap(), 0);
    // the round is over; once the file reads, the next round indexes it
    std::fs::write(&path, &good).unwrap();
    assert_eq!(phone.index_fulltext(50).unwrap(), 1);
    assert_eq!(phone.search("remyelination".into(), 10).unwrap().len(), 1);
    // reindex() does the same
    std::fs::write(&path, &bad).unwrap();
    // (an edit reindexes the paper, reading its text again)
    mac.update_meta(p.id.clone(), PaperMeta { abstract_text: "Lesions.".into(), ..sample() }).unwrap();
    std::fs::write(&path, &good).unwrap();
    assert_eq!(mac.index_fulltext(50).unwrap(), 1);
    assert_eq!(mac.search("remyelination".into(), 10).unwrap().len(), 1);
}

#[test]
fn fulltext_index_repairs_rows_stored_empty_by_older_versions() {
    let root = tmp().join("lib");
    let mac = open(&root, "mac");
    let p = mac.add_paper(sample(), None, None, Some("remyelination by oligodendrocytes".into())).unwrap();
    let cache = root.parent().unwrap().join("lib-cache-mac").join("index.sqlite");
    {
        // what an older version left after a failed read: no text, the file's signature
        let mut g = mac.inner.lock().unwrap();
        let notes = notes_text(&g.state, &p.id);
        let len = std::fs::metadata(g.store.file_path(&p.id, FileKind::Fulltext)).unwrap().len();
        let meta = g.state.papers[&p.id].meta.clone();
        g.index.upsert(&p.id, &meta, &notes, "", &index::signature(&meta, &notes, len)).unwrap();
    }
    drop(mac);
    rusqlite::Connection::open(&cache).unwrap().execute_batch("PRAGMA user_version = 0;").unwrap();
    let mac = open(&root, "mac");
    assert_eq!(mac.index_fulltext(50).unwrap(), 1);
    assert_eq!(mac.search("remyelination".into(), 10).unwrap().len(), 1);
}

#[test]
fn search_among_finds_a_collections_matches_below_the_rest_of_the_library() {
    let root = tmp().join("lib");
    let mac = open(&root, "mac");
    // many papers with the word in their titles rank above one that has it only in its text
    for i in 0..5 {
        mac.add_paper(PaperMeta { title: format!("Microglia in lesions {i}"), doi: format!("10.1000/m{i}"), ..Default::default() }, None, None, None).unwrap();
    }
    let ours = mac
        .add_paper(PaperMeta { title: "Spatial atlas of the spinal cord".into(), doi: "10.1000/ours".into(), ..Default::default() }, None, None, Some("activated microglia near the lesion".into()))
        .unwrap();
    let other = mac.add_paper(PaperMeta { title: "Unrelated".into(), doi: "10.1000/x".into(), ..Default::default() }, None, None, None).unwrap();
    // what the apps did: the best 3 of the library, then the collection's among them
    assert!(mac.search("microglia".into(), 3).unwrap().iter().all(|h| h.paper.id != ours.id));
    let hits = mac.search_among("microglia".into(), 3, vec![ours.id.clone(), other.id.clone()]).unwrap();
    assert_eq!(hits.iter().map(|h| h.paper.id.clone()).collect::<Vec<_>>(), vec![ours.id.clone()]);
    assert!(hits[0].snippet.contains("[microglia]"), "{}", hits[0].snippet);
    // best first, among the allowed
    let ids: Vec<String> = mac.full_papers(PaperFilter::default(), SortKey::Added).into_iter().map(|p| p.id).collect();
    let all = mac.search_among("microglia".into(), 10, ids).unwrap();
    assert_eq!(all.len(), 6);
    assert_eq!(all.last().unwrap().paper.id, ours.id);
    // an identifier and filters stay within the set
    assert!(mac.search_among("10.1000/m1".into(), 10, vec![ours.id.clone()]).unwrap().iter().all(|h| h.paper.id == ours.id));
    assert!(mac.search_among("microglia year:1999".into(), 10, vec![ours.id.clone()]).unwrap().is_empty());
}

#[test]
fn damaged_log_records_are_reported_and_kept() {
    let root = tmp().join("lib");
    let mac = open(&root, "mac");
    mac.add_paper(sample(), None, None, None).unwrap();
    assert!(mac.log_problems().is_empty());
    let log = root.join("ops").join("mac.jsonl");
    let good = std::fs::read_to_string(&log).unwrap();
    // a damaged record in the middle, and a last line cut short (an append that didn't finish)
    let damaged = format!("{{\"at\": 12, \"devi\x00ce\n{good}{{\"at\":1");
    std::fs::write(&log, &damaged).unwrap();
    let phone = open(&root, "phone");
    assert_eq!(phone.full_papers(PaperFilter::default(), SortKey::Added).len(), 1);
    assert_eq!(phone.log_problems(), vec![LogProblem { log: "mac.jsonl".into(), line: 1 }]);
    // never deleted or rewritten
    assert_eq!(std::fs::read_to_string(&log).unwrap(), damaged);
    // a cut-short last line alone is no problem
    std::fs::write(&log, format!("{good}{{\"at\":1")).unwrap();
    assert!(phone.refresh().unwrap());
    assert!(phone.log_problems().is_empty());
}

fn note_on(paper: &str, quote: &str) -> Annotation {
    Annotation {
        id: String::new(),
        paper_id: paper.into(),
        kind: AnnotationKind::Highlight,
        color: "yellow".into(),
        location: "epub:ch01.xhtml".into(),
        position: "{}".into(),
        quote: quote.into(),
        prefix: String::new(),
        suffix: String::new(),
        note: "remember".into(),
        created: 0,
        modified: 0,
        spans: String::new(),
    }
}

#[test]
fn recently_deleted_hides_a_paper_and_restore_brings_it_back() {
    let root = tmp().join("lib");
    let mac = open(&root, "mac");
    let p = mac.add_paper(sample(), Some(b"%PDF-1.7 fake".to_vec()), None, Some("in situ sequencing of oligodendrocytes".into())).unwrap();
    let other = mac.add_paper(sample_doi("10.1/other"), None, None, None).unwrap();
    mac.index_fulltext(50).unwrap();
    mac.save_annotation(note_on(&p.id, "centrifugal manner")).unwrap();
    mac.set_tag(p.id.clone(), "MS".into(), true).unwrap();
    let col = mac.create_collection("Thesis".into(), None).unwrap();
    mac.set_membership(col.id.clone(), p.id.clone(), true).unwrap();
    let key = mac.paper(p.id.clone()).unwrap().cite_key;
    assert_eq!(mac.search("oligodendrocytes".into(), 10).unwrap().len(), 1);

    mac.delete_paper(p.id.clone()).unwrap();
    let phone = open(&root, "phone");
    for lib in [&mac, &phone] {
        assert!(lib.paper(p.id.clone()).is_none());
        assert_eq!(lib.full_papers(PaperFilter::default(), SortKey::Added).iter().map(|x| x.id.clone()).collect::<Vec<_>>(), vec![other.id.clone()]);
        assert!(lib.search("oligodendrocytes".into(), 10).unwrap().is_empty());
        assert!(lib.search("Cellular architecture".into(), 10).unwrap().iter().all(|h| h.paper.id != p.id));
        assert!(lib.search("doi:10.1016/j.cell.2024.02.030".into(), 10).unwrap().iter().all(|h| h.paper.id != p.id));
        assert!(lib.find_by_doi(sample().doi).is_none());
        assert!(lib.tags().is_empty());
        assert_eq!(lib.collections()[0].paper_count, 0);
        assert!(lib.annotations(p.id.clone()).is_empty());
        assert!(lib.find_annotations(highlight::AnnotationFilter::default()).is_empty());
        assert_eq!(lib.export_bibtex(vec![p.id.clone()]), lib.export_bibtex(vec![]));
        let t = lib.trashed_papers();
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].paper.id, p.id);
        assert_eq!(t[0].paper.annotation_count, 1);
        assert!(t[0].paper.has_pdf);
        assert_eq!(t[0].purge_at - t[0].trashed_at, TRASH_MS);
    }
    // the files stay where they are
    assert!(root.join(format!("papers/{}/paper.pdf", p.id)).exists());
    assert!(root.join(format!("papers/{}/fulltext.txt", p.id)).exists());
    // moving it there again changes nothing
    mac.delete_paper(p.id.clone()).unwrap();
    assert_eq!(mac.trashed_papers().len(), 1);

    // put back on the phone: everything comes back, on the Mac too
    let back = phone.restore_paper(p.id.clone()).unwrap();
    assert_eq!(back.cite_key, key);
    assert!(mac.refresh().unwrap());
    for lib in [&mac, &phone] {
        let q = lib.paper(p.id.clone()).unwrap();
        assert!(q.has_pdf);
        assert_eq!(q.tags, vec!["MS".to_string()]);
        assert_eq!(q.collections, vec![col.id.clone()]);
        assert_eq!(q.annotation_count, 1);
        assert_eq!(lib.annotations(p.id.clone())[0].quote, "centrifugal manner");
        assert!(lib.trashed_papers().is_empty());
        lib.index_fulltext(50).unwrap();
        assert_eq!(lib.search("oligodendrocytes".into(), 10).unwrap().len(), 1);
    }
    // a paper in neither: not found
    assert!(mac.restore_paper("nope".into()).is_err());
}

#[test]
fn a_restored_paper_whose_key_was_taken_gets_a_free_one() {
    let root = tmp().join("lib");
    let mac = open(&root, "mac");
    let a = mac.add_paper(sample_doi("10.1/a"), None, None, None).unwrap();
    mac.set_cite_key(a.id.clone(), "kukanja-ms".into()).unwrap();
    mac.delete_paper(a.id.clone()).unwrap();
    // its key is free while it is away
    let b = mac.add_paper(sample_doi("10.1/b"), None, None, None).unwrap();
    assert_eq!(mac.set_cite_key(b.id.clone(), "kukanja-ms".into()).unwrap(), "kukanja-ms");
    let back = mac.restore_paper(a.id.clone()).unwrap();
    assert_eq!(back.cite_key, "kukanja-msa");
    assert_eq!(mac.paper(b.id.clone()).unwrap().cite_key, "kukanja-ms");
    assert_eq!(open(&root, "phone").paper(a.id.clone()).unwrap().cite_key, "kukanja-msa");
}

#[test]
fn recently_deleted_is_emptied_after_thirty_days_and_never_of_a_restored_paper() {
    let root = tmp().join("lib");
    let mac = open(&root, "mac");
    let gone = mac.add_paper(sample_doi("10.1/gone"), Some(b"%PDF-1.7 a".to_vec()), None, None).unwrap();
    let back = mac.add_paper(sample_doi("10.1/back"), Some(b"%PDF-1.7 b".to_vec()), None, None).unwrap();
    let kept = mac.add_paper(sample_doi("10.1/kept"), None, None, None).unwrap();
    mac.delete_paper(gone.id.clone()).unwrap();
    mac.delete_paper(back.id.clone()).unwrap();
    let at = mac.trashed_papers().iter().find(|t| t.paper.id == gone.id).unwrap().trashed_at;
    // put back on another device
    let phone = open(&root, "phone");
    phone.restore_paper(back.id.clone()).unwrap();

    // before 30 days: nothing
    assert!(mac.purge_trash(at + TRASH_MS - 1).unwrap().is_empty());
    assert_eq!(mac.trashed_papers().len(), 1, "the Mac read the phone's log first");
    assert!(root.join(format!("papers/{}/paper.pdf", gone.id)).exists());
    // after: deleted for good, files and all, on every device
    let far = at + TRASH_MS;
    assert_eq!(mac.purge_trash(far).unwrap(), vec![gone.id.clone()]);
    assert!(mac.trashed_papers().is_empty());
    assert!(!root.join(format!("papers/{}", gone.id)).exists());
    assert!(mac.restore_paper(gone.id.clone()).is_err());
    // the restored one, and the one never deleted, stay
    assert!(mac.paper(back.id.clone()).unwrap().has_pdf);
    assert!(mac.paper(kept.id.clone()).is_some());
    assert!(root.join(format!("papers/{}/paper.pdf", back.id)).exists());
    // again: nothing more
    assert!(mac.purge_trash(far).unwrap().is_empty());
    assert!(phone.refresh().unwrap());
    assert!(phone.trashed_papers().is_empty());
    assert!(phone.paper(gone.id.clone()).is_none());
    assert!(phone.purge_trash(far * 2).unwrap().is_empty());
    assert_eq!(phone.full_papers(PaperFilter::default(), SortKey::Added).len(), 2);

    // a paper deleted again later counts from then
    phone.delete_paper(back.id.clone()).unwrap();
    let again = phone.trashed_papers()[0].trashed_at;
    assert!(again > at);
    assert!(phone.purge_trash(again + TRASH_MS - 1).unwrap().is_empty());
    assert_eq!(phone.purge_trash(again + TRASH_MS).unwrap(), vec![back.id.clone()]);
}

#[test]
fn recently_deleted_waits_for_unread_logs() {
    let root = tmp().join("lib");
    let mac = open(&root, "mac");
    let p = mac.add_paper(sample(), None, None, None).unwrap();
    mac.delete_paper(p.id.clone()).unwrap();
    let at = mac.trashed_papers()[0].trashed_at;
    // another device's log iCloud hasn't downloaded yet may have it put back
    std::fs::write(root.join("ops").join(".ipad.jsonl.icloud"), b"").unwrap();
    assert!(mac.purge_trash(at + 2 * TRASH_MS).unwrap().is_empty());
    assert_eq!(mac.trashed_papers().len(), 1);
    std::fs::remove_file(root.join("ops").join(".ipad.jsonl.icloud")).unwrap();
    assert_eq!(mac.purge_trash(at + 2 * TRASH_MS).unwrap(), vec![p.id]);
}

#[test]
fn deleting_for_good_loses_to_a_put_back_this_device_had_not_seen() {
    let root = tmp().join("lib");
    let mac = open(&root, "mac");
    let p = mac.add_paper(sample_doi("10.1/back"), Some(b"%PDF-1.7 b".to_vec()), None, None).unwrap();
    mac.delete_paper(p.id.clone()).unwrap();
    // put back on the phone; the Mac hasn't read the phone's log yet, so its Recently Deleted
    // still has it, and Delete Now is chosen there
    let phone = open(&root, "phone");
    phone.restore_paper(p.id.clone()).unwrap();
    assert_eq!(mac.trashed_papers().len(), 1);
    let e = mac.delete_paper_now(p.id.clone()).unwrap_err();
    assert!(e.to_string().contains("put back"), "{e}");
    // the put-back wins, on both, and its files stay
    assert!(mac.paper(p.id.clone()).is_some());
    assert!(mac.trashed_papers().is_empty());
    assert!(root.join(format!("papers/{}/paper.pdf", p.id)).exists());
    phone.refresh().unwrap();
    assert!(phone.paper(p.id.clone()).is_some());
    // deleted for good from the library itself (not from Recently Deleted): gone
    mac.delete_paper_now(p.id.clone()).unwrap();
    assert!(mac.paper(p.id.clone()).is_none() && mac.trashed_papers().is_empty());
}

#[test]
fn a_put_back_wins_over_deleting_for_good_whatever_order_the_logs_have() {
    let root = tmp().join("lib");
    std::fs::create_dir_all(root.join("ops")).unwrap();
    let mut mac = String::new();
    for id in ["p1", "p2", "p3", "p4"] {
        mac += &format!("{{\"at\":1000,\"device\":\"mac\",\"op\":\"add_paper\",\"paper\":\"{id}\",\"meta\":{{\"title\":\"Paper {id}\"}}}}\n");
        mac += &format!("{{\"at\":2000,\"device\":\"mac\",\"op\":\"set_trashed\",\"paper\":\"{id}\",\"trashed\":true}}\n");
    }
    // Delete Now on the Mac at 3000, of each as it was moved to Recently Deleted at 2000; p3's
    // by an older version (no time)
    for id in ["p1", "p2", "p4"] {
        mac += &format!("{{\"at\":3000,\"device\":\"mac\",\"op\":\"delete_paper\",\"paper\":\"{id}\",\"trashed_at\":2000}}\n");
    }
    mac += "{\"at\":3000,\"device\":\"mac\",\"op\":\"delete_paper\",\"paper\":\"p3\"}\n";
    // the phone, not having seen that, puts p1 and p3 back after it (its clock ahead), and p4
    // back and into Recently Deleted again before it
    let phone = concat!(
        r#"{"at":4000,"device":"phone","op":"set_trashed","paper":"p1","trashed":false}"#, "\n",
        r#"{"at":4000,"device":"phone","op":"set_trashed","paper":"p3","trashed":false}"#, "\n",
        r#"{"at":2500,"device":"phone","op":"set_trashed","paper":"p4","trashed":false}"#, "\n",
        r#"{"at":2600,"device":"phone","op":"set_trashed","paper":"p4","trashed":true}"#, "\n",
    );
    std::fs::write(root.join("ops/mac.jsonl"), &mac).unwrap();
    std::fs::write(root.join("ops/phone.jsonl"), phone).unwrap();
    let lib = open(&root, "ipad");
    assert!(lib.log_problems().is_empty(), "{:?}", lib.log_problems());
    // p1 put back: in the library; p2 deleted; p3 deleted by an older version: deleted, as
    // before; p4 in Recently Deleted from the phone's time
    assert_eq!(lib.full_papers(PaperFilter::default(), SortKey::Added).iter().map(|p| p.id.clone()).collect::<Vec<_>>(), vec!["p1".to_string()]);
    let t = lib.trashed_papers();
    assert_eq!(t.iter().map(|t| (t.paper.id.as_str(), t.trashed_at)).collect::<Vec<_>>(), vec![("p4", 2600)]);
    assert!(lib.restore_paper("p2".into()).is_err() && lib.restore_paper("p3".into()).is_err());
    // what this version writes, an older version reads as a plain delete
    lib.delete_paper_now("p4".into()).unwrap();
    let mine = std::fs::read_to_string(root.join("ops/ipad.jsonl")).unwrap();
    let line = mine.lines().find(|l| l.contains("delete_paper")).unwrap();
    assert!(line.contains(r#""trashed_at":2600"#), "{line}");
    #[derive(serde::Deserialize)]
    #[serde(tag = "op", rename_all = "snake_case")]
    #[allow(dead_code)]
    enum OlderOp {
        DeletePaper { paper: String },
    }
    assert!(matches!(serde_json::from_str::<OlderOp>(line).unwrap(), OlderOp::DeletePaper { paper } if paper == "p4"));
    assert!(lib.trashed_papers().is_empty());
}

#[test]
fn logs_with_recently_deleted_and_newer_ops_replay() {
    // a log as an older version writes it (no set_trashed), and a newer device's
    let root = tmp().join("lib");
    std::fs::create_dir_all(root.join("ops")).unwrap();
    let old = concat!(
        r#"{"at":1000,"device":"old","op":"add_paper","paper":"p1","meta":{"title":"Old paper","authors":["Ada Lovelace"],"date":"1843"}}"#, "\n",
        r#"{"at":1001,"device":"old","op":"add_paper","paper":"p2","meta":{"title":"Other paper"}}"#, "\n",
        // the older device tags it after it was deleted on the newer one: it stays deleted
        r#"{"at":3000,"device":"old","op":"tag","paper":"p1","tag":"history","present":true}"#, "\n",
    );
    let new = concat!(
        r#"{"at":2000,"device":"new","op":"set_trashed","paper":"p1","trashed":true}"#, "\n",
        r#"{"at":2001,"device":"new","op":"set_trashed","paper":"p2","trashed":true}"#, "\n",
        r#"{"at":2002,"device":"new","op":"set_trashed","paper":"p2","trashed":false}"#, "\n",
        // an op of a version after this one: skipped quietly, as older versions skip set_trashed
        r#"{"at":2003,"device":"new","op":"set_something_new","paper":"p2","value":7}"#, "\n",
    );
    std::fs::write(root.join("ops/old.jsonl"), old).unwrap();
    std::fs::write(root.join("ops/new.jsonl"), new).unwrap();
    let lib = open(&root, "mac");
    assert!(lib.log_problems().is_empty(), "{:?}", lib.log_problems());
    assert_eq!(lib.full_papers(PaperFilter::default(), SortKey::Added).iter().map(|p| p.id.clone()).collect::<Vec<_>>(), vec!["p2".to_string()]);
    let t = lib.trashed_papers();
    assert_eq!(t.len(), 1);
    assert_eq!((t[0].paper.id.as_str(), t[0].trashed_at), ("p1", 2000));
    assert_eq!(t[0].paper.tags, vec!["history".to_string()]);
    // what this version writes is what the log above has
    lib.restore_paper("p1".into()).unwrap();
    let mine = std::fs::read_to_string(root.join("ops/mac.jsonl")).unwrap();
    assert!(mine.contains(r#""op":"set_trashed","paper":"p1","trashed":false"#), "{mine}");
    // an older version reads that line as one it doesn't know (and skipped it)
    #[derive(serde::Deserialize)]
    #[serde(tag = "op", rename_all = "snake_case")]
    #[allow(dead_code)]
    enum OlderOp {
        AddPaper { paper: String },
        DeletePaper { paper: String },
    }
    let line = mine.lines().find(|l| l.contains("set_trashed")).unwrap();
    assert!(serde_json::from_str::<OlderOp>(line).is_err());
    // a damaged record is still reported
    std::fs::write(root.join("ops/new.jsonl"), format!("{new}{{\"at\": 9, \"op\": \n{{}}\n")).unwrap();
    lib.refresh().unwrap();
    assert_eq!(lib.log_problems().len(), 2, "{:?}", lib.log_problems());
}

#[test]
fn copy_with_citation_quotes_the_passage_cites_it_and_links_the_paper() {
    let root = tmp().join("lib");
    let lib = open(&root, "mac");
    let p = lib.add_paper(sample(), None, None, None).unwrap();
    // one line, in curly quotes (the passage's own quotation marks left to them), cited author–year
    let t = lib.quote_with_citation(p.id.clone(), "  “Cells were\n washed twice.” ".into(), "".into()).unwrap();
    assert_eq!(t, format!("“Cells were washed twice.” (Kukanja et al., 2024)\nlunta://open?id={}", p.id));
    // a saved highlight: the link opens the paper at it
    let t = lib.quote_with_citation(p.id.clone(), "x".into(), "ab-12".into()).unwrap();
    assert!(t.ends_with(&format!("lunta://open?id={}&highlight=ab-12", p.id)), "{t}");
    assert!(lib.quote_with_citation("nope".into(), "x".into(), "".into()).is_none());
    let two = PaperMeta { authors: vec!["A. Smith".into(), "B. Lee".into()], date: "2019".into(), ..Default::default() };
    assert_eq!(export::in_text_citation(&two), "(Smith & Lee, 2019)");
    assert_eq!(export::in_text_citation(&PaperMeta { title: "Atlas".into(), ..Default::default() }), "(“Atlas”, n.d.)");
}

#[test]
fn synced_ops_with_unsafe_paper_ids_never_reach_the_filesystem() {
    use crate::store::OpKind;
    let base = tmp();
    let root = base.join("lib");
    let mac = open(&root, "mac");
    mac.add_paper(sample(), None, None, None).unwrap();
    // folders outside the library that a crafted (synced) op names as a paper's
    let outside = base.join("victim");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("fulltext.txt"), "outside the library").unwrap();
    let absolute = base.join("absolute");
    std::fs::create_dir_all(&absolute).unwrap();
    std::fs::write(absolute.join("fulltext.txt"), "outside the library").unwrap();
    let bad = ["../../victim".to_string(), absolute.to_string_lossy().to_string(), "a\\..\\..".to_string(), ".".to_string(), String::new()];
    for (i, id) in bad.iter().enumerate() {
        write_op(&root, "evil", 10 + i as i64, OpKind::AddPaper { paper: id.clone(), meta: sample_doi(&format!("10.1/x{i}")) });
        write_op(&root, "evil", 20 + i as i64, OpKind::SetTrashed { paper: id.clone(), trashed: true });
    }
    assert!(mac.refresh().unwrap());
    // the ops are skipped: no paper, nothing in Recently Deleted, and reported like damaged records
    assert_eq!(mac.full_papers(PaperFilter::default(), SortKey::Added).len(), 1);
    assert!(mac.trashed_papers().is_empty());
    let problems = mac.log_problems();
    assert_eq!(problems.len(), 2 * bad.len(), "{problems:?}");
    assert!(problems.iter().all(|p| p.log == "evil.jsonl"));
    // asked for by such an id (an agent, a link): nothing outside the library is read or deleted
    for id in &bad {
        assert_eq!(mac.file_path(id.clone(), FileKind::Fulltext), None, "{id}");
        assert_eq!(mac.file_status(id.clone(), FileKind::Fulltext), FileStatus::Missing);
        let _ = mac.delete_paper_now(id.clone());
        assert!(mac.attach_file(id.clone(), FileKind::Fulltext, b"x".to_vec()).is_err(), "{id}");
    }
    assert!(outside.join("fulltext.txt").exists());
    assert!(absolute.join("fulltext.txt").exists());
    // and this device never writes an op with such an id
    let before = std::fs::read_to_string(root.join("ops").join("mac.jsonl")).unwrap();
    assert!(mac.set_read("../../victim".into(), true).is_err());
    assert_eq!(std::fs::read_to_string(root.join("ops").join("mac.jsonl")).unwrap(), before);
}

#[cfg(unix)]
#[test]
fn a_symlinked_paper_folder_is_not_followed() {
    let base = tmp();
    let root = base.join("lib");
    let mac = open(&root, "mac");
    let p = mac.add_paper(sample(), None, None, Some("the paper's own text".into())).unwrap();
    let outside = base.join("elsewhere");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("fulltext.txt"), "outside the library").unwrap();
    let dir = root.join("papers").join(&p.id);
    std::fs::remove_dir_all(&dir).unwrap();
    std::os::unix::fs::symlink(&outside, &dir).unwrap();
    assert_eq!(mac.file_path(p.id.clone(), FileKind::Fulltext), None);
    assert!(mac.attach_file(p.id.clone(), FileKind::Pdf, b"%PDF-1.4".to_vec()).is_err());
    assert!(!outside.join("paper.pdf").exists());
    mac.delete_paper_now(p.id.clone()).unwrap();
    assert!(outside.join("fulltext.txt").exists());
}

#[test]
fn an_append_after_a_cut_short_last_record_starts_a_new_line() {
    let root = tmp().join("lib");
    let mac = open(&root, "mac");
    mac.add_paper(sample(), None, None, None).unwrap();
    let log = root.join("ops").join("mac.jsonl");
    // an append cut short (the app quit mid-write)
    let good = std::fs::read_to_string(&log).unwrap();
    std::fs::write(&log, format!("{good}{{\"at\":1, \"devi")).unwrap();
    let mac = open(&root, "mac");
    let second = mac.add_paper(sample_doi("10.1/second"), None, None, None).unwrap();
    // the new record is whole and replayed; the cut-short one is reported, and kept aside
    let phone = open(&root, "phone");
    assert!(phone.paper(second.id.clone()).is_some());
    assert_eq!(phone.log_problems(), vec![LogProblem { log: "mac.jsonl".into(), line: good.lines().count() as u32 + 1 }]);
    let kept: Vec<String> = std::fs::read_dir(root.join("ops"))
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.starts_with(".mac.jsonl.cut-short-"))
        .collect();
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(std::fs::read_to_string(root.join("ops").join(&kept[0])).unwrap(), "{\"at\":1, \"devi");
    // a whole last record that only lacks its line end is not damaged: it's completed
    let text = std::fs::read_to_string(&log).unwrap();
    std::fs::write(&log, text.trim_end_matches('\n')).unwrap();
    let mac = open(&root, "mac");
    let third = mac.add_paper(sample_doi("10.1/third"), None, None, None).unwrap();
    let phone = open(&root, "phone");
    assert!(phone.paper(second.id.clone()).is_some() && phone.paper(third.id).is_some());
    assert_eq!(phone.log_problems().len(), 1);
}

// ---- Keep Away from AI ----

#[test]
fn keep_away_from_ai_syncs_and_hides_the_paper_from_agents() {
    let root = tmp();
    let mac = open(&root, "mac");
    // two papers with the same base key: the private one has it, the other the next one
    let mut m = sample();
    m.title = "Cellular manuscript under review".into();
    m.doi = String::new();
    let secret = mac.add_paper(m, None, None, Some("Lesions grow at the rim.\n".into())).unwrap();
    let other = mac.add_paper(sample(), None, None, None).unwrap();
    mac.add_highlight(secret.id.clone(), "grow at the rim".into(), None, "yellow".into(), "ask the authors".into()).unwrap();
    let coll = mac.create_collection("Review".into(), None).unwrap();
    mac.set_membership(coll.id.clone(), secret.id.clone(), true).unwrap();
    assert!(!mac.paper(secret.id.clone()).unwrap().keep_from_ai);
    mac.set_keep_from_ai(secret.id.clone(), true).unwrap();
    mac.set_keep_from_ai(secret.id.clone(), true).unwrap(); // already so: nothing written
    mac.set_keep_from_ai("not-a-paper".into(), true).unwrap();

    // no model is given any of it, on this device or online
    let msg = kept_from_ai_message();
    let e = mac.explanation_prompt(secret.id.clone(), "grow at the rim".into(), 0, String::new(), String::new()).unwrap_err();
    assert_eq!(e.to_string(), msg);
    assert_eq!(mac.summary_prompt(secret.id.clone(), String::new(), String::new(), 0).unwrap_err().to_string(), msg);
    let both = vec![secret.id.clone(), other.id.clone()];
    let o = mac.outline_prompt(both.clone(), String::new(), 40);
    assert!(!o.prompt.contains("ask the authors") && !o.prompt.contains("grow at the rim"), "{}", o.prompt);
    let plan = mac.summary_plan(both.clone(), String::new(), crate::outline::summary::SummaryLength::Short, crate::outline::summary::SummaryStyle::Prose, 25, 6);
    assert!(plan.sources.is_empty(), "only the locked paper has highlights");
    let t = mac.tidy_topic_prompt(60);
    assert!(!t.prompt.contains("manuscript under review") && !t.ids.contains(&secret.id), "{}", t.prompt);
    // the outline without a model still lists its highlights (the user's own view)
    assert_eq!(mac.outline_from_highlights(both, String::new(), None, None).items, 1);

    // on another device: the same paper, marked, and nothing else changed
    let phone = open(&root, "phone");
    let p = phone.paper(secret.id.clone()).unwrap();
    assert!(p.keep_from_ai);
    assert_eq!(phone.kept_from_ai(), vec![secret.id.clone()]);
    assert_eq!(phone.annotations(secret.id.clone()).len(), 1);
    assert_eq!(phone.full_papers(PaperFilter::default(), SortKey::Added).len(), 2);

    // as an agent sees it: not there at all, the other paper's key unchanged
    let cache = root.parent().unwrap().join(format!("{}-agent", root.file_name().unwrap().to_string_lossy()));
    let agent = Library::open_for_agent(root.to_string_lossy().into(), cache.to_string_lossy().into(), "agent-x".into()).unwrap();
    assert!(agent.paper(secret.id.clone()).is_none());
    assert_eq!(agent.full_papers(PaperFilter::default(), SortKey::Added).len(), 1);
    assert!(agent.annotations(secret.id.clone()).is_empty());
    assert!(agent.find_annotations(Default::default()).is_empty());
    assert!(agent.search("rim".into(), 10).unwrap().iter().all(|h| h.paper.id != secret.id));
    assert_eq!(agent.collections().iter().find(|c| c.id == coll.id).map(|c| c.paper_count), Some(0));
    assert_eq!(agent.paper(other.id.clone()).unwrap().cite_key, mac.paper(other.id.clone()).unwrap().cite_key);
    assert!(agent.kept_from_ai().is_empty());
    // in Recently Deleted too
    mac.delete_paper(secret.id.clone()).unwrap();
    let _ = agent.refresh();
    assert!(agent.trashed_papers().is_empty());
    assert_eq!(mac.trashed_papers().len(), 1);
    mac.restore_paper(secret.id.clone()).unwrap();

    // turned off: back for agents, with its highlight
    mac.set_keep_from_ai(secret.id.clone(), false).unwrap();
    let _ = agent.refresh();
    assert!(!agent.paper(secret.id.clone()).unwrap().keep_from_ai);
    assert_eq!(agent.annotations(secret.id.clone()).len(), 1);
    let ops = std::fs::read_to_string(root.join("ops/mac.jsonl")).unwrap();
    assert_eq!(ops.matches("\"op\":\"set_keep_from_ai\"").count(), 2, "{ops}");
}

#[test]
fn citation_search_shows_the_readers_findings() {
    let root = tmp().join("lib");
    let lib = open(&root, "mac");
    let mark = |paper: &str, kind: AnnotationKind, color: &str, quote: &str, note: &str| {
        lib.save_annotation(Annotation {
            id: String::new(), paper_id: paper.into(), kind, color: color.into(), location: "epub".into(), position: "0".into(),
            quote: quote.into(), prefix: String::new(), suffix: String::new(), note: note.into(), created: 0, modified: 0, spans: String::new(),
        }).unwrap()
    };
    let a = lib.add_paper(PaperMeta { title: "Microglia and remyelination".into(), doi: "10.1/a".into(), ..Default::default() }, None, None, None).unwrap();
    let b = lib.add_paper(PaperMeta { title: "Oligodendrocyte precursors".into(), doi: "10.1/b".into(), ..Default::default() }, None, None, None).unwrap();
    let c = lib.add_paper(PaperMeta { title: "Unrelated".into(), doi: "10.1/c".into(), ..Default::default() }, None, None, None).unwrap();
    let h1 = mark(&a.id, AnnotationKind::Highlight, "yellow", "Microglia   cleared myelin debris before remyelination.", "");
    let n1 = mark(&b.id, AnnotationKind::Note, "green", "Depleting microglia slowed remyelination", "Use for the grant, aim 2");
    mark(&b.id, AnnotationKind::Explanation, "Qwen3 4B", "microglia remyelination", "A model's words");
    mark(&b.id, AnnotationKind::Note, "agent", "", "microglia remyelination, from an agent");
    mark(&c.id, AnnotationKind::Highlight, "pink", "Nothing to see here", "");

    let hits = lib.search_citable_findings("microglia remyelination".into(), 10, 3);
    let ids: Vec<&str> = hits.iter().map(|h| h.paper.id.as_str()).collect();
    assert!(ids.contains(&a.id.as_str()) && ids.contains(&b.id.as_str()) && !ids.contains(&c.id.as_str()), "{ids:?}");
    let of = |id: &str| hits.iter().find(|h| h.paper.id == id).unwrap().findings.clone();
    let fa = of(&a.id);
    assert_eq!(fa.len(), 1);
    assert_eq!((fa[0].kind.as_str(), fa[0].quote.as_str()), ("highlight", "Microglia cleared myelin debris before remyelination."));
    assert_eq!(fa[0].link, format!("lunta://open?id={}&highlight={}", a.id, h1.id));
    // the reader's note and an agent's note (marked "agent"), no model explanation
    let fb = of(&b.id);
    assert_eq!(fb.len(), 2, "{fb:?}");
    let own = fb.iter().find(|f| f.annotation_id == n1.id).unwrap();
    assert_eq!((own.note.as_str(), own.color.as_str()), ("Use for the grant, aim 2", "green"));
    assert!(fb.iter().any(|f| f.color == "agent" && f.note == "microglia remyelination, from an agent"), "{fb:?}");

    // a paper the search itself left out (here by the limit) still comes with its findings
    let one = lib.search_citable_findings("microglia remyelination".into(), 1, 3);
    assert_eq!(one.len(), 2);
    assert_eq!(one.iter().map(|h| h.findings.len()).sum::<usize>(), 3);
    // per paper at most `per_paper`, newest first
    std::thread::sleep(std::time::Duration::from_millis(5));
    mark(&a.id, AnnotationKind::Underline, "blue", "Remyelination failed without microglia", "");
    let two = lib.search_citable_findings("microglia remyelination".into(), 10, 1);
    let fa = &two.iter().find(|h| h.paper.id == a.id).unwrap().findings;
    assert_eq!((fa.len(), fa[0].kind.as_str()), (1, "underline"));
    // long passages are shortened; papers in Recently Deleted are left out
    let long = format!("microglia remyelination {}", "word ".repeat(300));
    mark(&c.id, AnnotationKind::Highlight, "pink", &long, "");
    let fc = lib.search_citable_findings("microglia remyelination".into(), 10, 3).into_iter().find(|h| h.paper.id == c.id).unwrap().findings;
    assert!(fc[0].quote.chars().count() <= 601 && fc[0].quote.ends_with('…'));
    lib.delete_paper(b.id.clone()).unwrap();
    assert!(!lib.search_citable_findings("microglia remyelination".into(), 10, 3).iter().any(|h| h.paper.id == b.id));
    assert!(lib.search_citable_findings("  ".into(), 10, 3).is_empty());
}

/// The date added (`SetAdded`): read from an export's `date-added`, kept when earlier on a second
/// import, shown and sorted by, the earliest kept when merging; citation keys don't move.
#[test]
fn date_added_from_an_export() {
    use crate::import::date_added_ms;
    assert_eq!(date_added_ms("2019-03-14 10:21:33 +0000"), Some(1_552_558_893_000));
    assert_eq!(date_added_ms("2019-03-14T11:21:33+01:00"), Some(1_552_558_893_000));
    assert_eq!(date_added_ms("2019-03-14T10:21:33"), Some(1_552_558_893_000));
    assert_eq!(date_added_ms("2019-03-14"), Some(1_552_521_600_000));
    assert_eq!(date_added_ms("14/03/2019"), None);
    assert_eq!(date_added_ms("2999-01-01"), None);
    assert_eq!(date_added_ms("1960-01-01"), None);

    let bib = "@article{a, title = {Old paper on rims}, author = {Smith, Jo}, year = {2018}, doi = {10.1000/old}, date-added = {2019-03-14 10:21:33 +0000}}\n\
               @article{b, title = {A newer paper on rims}, author = {Lee, Al}, year = {2020}, doi = {10.1000/new}, creationdate = {2021-03-04T10:22:33}}\n\
               @article{c, title = {No date added here at all}, year = {2020}}\n";
    let e = import::parse_bibtex(bib);
    assert_eq!(e.iter().map(|x| x.added).collect::<Vec<_>>(), vec![1_552_558_893_000, 1_614_853_353_000, 0]);
    let root = tmp().join("lib");
    let lib = open(&root, "mac");
    let keys_before: Vec<String>;
    let r = lib.import_entries(e).unwrap();
    assert_eq!(r.added, 3);
    let old = lib.find_by_doi("10.1000/old".into()).unwrap();
    assert_eq!(old.added, 1_552_558_893_000);
    let none = lib.full_papers(PaperFilter::default(), SortKey::Added).into_iter().find(|p| p.meta.title.starts_with("No date")).unwrap();
    assert!(none.added > 1_700_000_000_000, "the import's time");
    // newest added first
    let order: Vec<String> = lib.full_papers(PaperFilter::default(), SortKey::Added).into_iter().map(|p| p.meta.doi).collect();
    assert_eq!(order, vec!["".to_string(), "10.1000/new".into(), "10.1000/old".into()]);
    keys_before = lib.full_papers(PaperFilter::default(), SortKey::Title).into_iter().map(|p| p.cite_key).collect();
    // importing again: kept; an export with a later date doesn't move it
    lib.import_entries(import::parse_bibtex(&bib.replace("2019-03-14", "2020-01-01"))).unwrap();
    assert_eq!(lib.paper(old.id.clone()).unwrap().added, 1_552_558_893_000);
    // set by hand, synced to another device
    lib.set_date_added(none.id.clone(), 1_500_000_000_000).unwrap();
    let other = open(&root, "iphone");
    assert_eq!(other.paper(none.id.clone()).unwrap().added, 1_500_000_000_000);
    assert!(lib.set_date_added("no-such-paper".into(), 1).is_err());
    let keys_after: Vec<String> = lib.full_papers(PaperFilter::default(), SortKey::Title).into_iter().map(|p| p.cite_key).collect();
    assert_eq!(keys_before, keys_after, "citation keys go by when the paper came into Lunta");
    // merged: the earliest date added of the two
    let dup = lib.add_paper(PaperMeta { title: "Old paper on rims (copy)".into(), ..Default::default() }, None, None, None).unwrap();
    let kept = lib.merge_papers(dup.id.clone(), vec![old.id.clone()]).unwrap();
    assert_eq!(kept.added, 1_552_558_893_000);
}

/// Boolean search, as in ReadCube Papers (a user's request, issue #2): AND, OR, NOT in capitals,
/// -word, brackets, with fields.
#[test]
fn search_with_and_or_not_and_brackets() {
    use index::fts_query as q;
    // as before: words are ANDed; lower-case and/or/not are words
    assert_eq!(q("spatial omics"), "\"spatial\"* AND \"omics\"*");
    assert_eq!(q("cats and dogs"), "\"cats\"* AND \"and\"* AND \"dogs\"*");
    assert_eq!(q("spatial AND omics"), "\"spatial\"* AND \"omics\"*");
    assert_eq!(q("atlas OR census"), "\"atlas\"* OR \"census\"*");
    assert_eq!(q("spatial atlas OR census"), "(\"spatial\"* AND \"atlas\"*) OR \"census\"*");
    assert_eq!(q("spatial (atlas OR census)"), "\"spatial\"* AND (\"atlas\"* OR \"census\"*)");
    assert_eq!(q("atlas -mouse"), "\"atlas\"* NOT \"mouse\"*");
    assert_eq!(q("atlas NOT mouse NOT rat"), "(\"atlas\"* NOT \"mouse\"*) NOT \"rat\"*");
    assert_eq!(q("atlas -(mouse OR rat)"), "\"atlas\"* NOT (\"mouse\"* OR \"rat\"*)");
    assert_eq!(q("title:(atlas OR census) -author:lee"), "(title : \"atlas\"* OR title : \"census\"*) NOT authors : \"lee\"*");
    assert_eq!(q("-\"cell atlas\" brain"), "\"brain\"* NOT \"cell atlas\"");
    // a hyphen inside a word, a lone one, a number: not NOT
    assert_eq!(q("single-cell"), "\"single-cell\"*");
    assert_eq!(q("IL - 6 -5"), "\"IL\"* AND \"6\" AND \"5\"");
    // brackets that don't close, a stray one, operators with nothing beside them
    assert_eq!(q("(atlas OR census"), "\"atlas\"* OR \"census\"*");
    assert_eq!(q("atlas) census"), "\"atlas\"* AND \"census\"*");
    assert_eq!(q("OR atlas AND"), "\"atlas\"*");
    assert_eq!(q("NOT"), "");
    // only NOTs: no FTS5 query, but what the results must not match
    assert_eq!(index::fts_query_parts("-mouse NOT rat"), (String::new(), Some("\"mouse\"* OR \"rat\"*".into())));

    let root = tmp().join("lib");
    let lib = open(&root, "mac");
    let add = |title: &str, author: &str, doi: &str| {
        lib.add_paper(PaperMeta { title: title.into(), authors: vec![author.into()], date: "2020".into(), doi: doi.into(), ..Default::default() }, None, None, None)
            .unwrap()
            .id
    };
    let mouse = add("A spatial atlas of the mouse brain", "Jane Lee", "10.1000/b-1");
    let human = add("A spatial atlas of the human brain", "Ana Ruiz", "10.1000/b-2");
    let census = add("A cell census of the human cortex", "Jane Lee", "10.1000/b-3");
    let ids = |s: &str| {
        let mut v = lib.search(s.into(), 10).unwrap().into_iter().map(|h| h.paper.id).collect::<Vec<_>>();
        v.sort();
        v
    };
    let set = |v: &[&String]| {
        let mut v: Vec<String> = v.iter().map(|s| s.to_string()).collect();
        v.sort();
        v
    };
    assert_eq!(ids("atlas OR census"), set(&[&mouse, &human, &census]));
    assert_eq!(ids("atlas -mouse"), set(&[&human]));
    assert_eq!(ids("human AND (atlas OR census)"), set(&[&human, &census]));
    assert_eq!(ids("author:lee NOT title:mouse"), set(&[&census]));
    assert_eq!(ids("title:(atlas OR census) -author:lee"), set(&[&human]));
    // only NOTs: every paper but those
    assert_eq!(ids("-human"), set(&[&mouse]));
    assert_eq!(ids("-human year:2020"), set(&[&mouse]));
    assert_eq!(ids("-human year:2021"), Vec::<String>::new());
}

fn with_abstract() -> PaperMeta {
    PaperMeta { abstract_text: "Multiple sclerosis lesions change over time.".into(), ..sample() }
}

#[test]
fn the_list_leaves_abstracts_out_and_paper_gives_them() {
    let root = tmp().join("lib");
    let lib = open(&root, "mac");
    let p = lib.add_paper(with_abstract(), None, None, None).unwrap();
    let listed = lib.papers(PaperFilter::default(), SortKey::Added);
    assert_eq!(listed.len(), 1);
    assert!(listed[0].meta.abstract_text.is_empty() && listed[0].meta.abstract_left_out);
    assert_eq!(listed[0].meta.title, sample().title, "the rest of the details are there");
    let whole = lib.paper(p.id.clone()).unwrap();
    assert_eq!(whole.meta.abstract_text, with_abstract().abstract_text);
    assert!(!whole.meta.abstract_left_out);
    assert_eq!(lib.full_papers(PaperFilter::default(), SortKey::Added)[0].meta, whole.meta);
    // and `abstracts` gives them for many papers at once
    let a = lib.abstracts(vec![p.id.clone(), "not-a-paper".into()]);
    assert_eq!(a.len(), 1);
    assert_eq!(a[&p.id], with_abstract().abstract_text);
    // search still finds a paper by words in its abstract
    assert_eq!(lib.search("lesions change".into(), 10).unwrap().len(), 1);
}

#[test]
fn a_list_entry_saved_back_keeps_its_abstract() {
    let root = tmp().join("lib");
    let mac = open(&root, "mac");
    let p = mac.add_paper(with_abstract(), None, None, None).unwrap();
    let listed = mac.papers(PaperFilter::default(), SortKey::Added).remove(0);

    // saved back as it is, or with another detail changed: the abstract stays
    mac.update_meta(p.id.clone(), listed.meta.clone()).unwrap();
    let m = PaperMeta { title: "Edited from the list".into(), ..listed.meta.clone() };
    mac.update_meta(p.id.clone(), m).unwrap();
    let now = mac.paper(p.id.clone()).unwrap().meta;
    assert_eq!((now.title.as_str(), now.abstract_text.as_str()), ("Edited from the list", with_abstract().abstract_text.as_str()));
    assert!(!now.abstract_left_out, "the flag isn't stored");
    // nor written to the logs, and another device sees the abstract
    let logs: String = std::fs::read_dir(root.join("ops")).unwrap().map(|e| std::fs::read_to_string(e.unwrap().path()).unwrap_or_default()).collect();
    assert!(!logs.contains("abstract_left_out"));
    assert_eq!(open(&root, "phone").paper(p.id.clone()).unwrap().meta.abstract_text, with_abstract().abstract_text);

    // an abstract typed into a list entry's meta is saved
    let typed = PaperMeta { abstract_text: "A new abstract.".into(), ..listed.meta.clone() };
    mac.update_meta(p.id.clone(), typed).unwrap();
    assert_eq!(mac.paper(p.id.clone()).unwrap().meta.abstract_text, "A new abstract.");

    // filling in details from a list entry's meta keeps it too
    mac.fill_in(p.id.clone(), mac.papers(PaperFilter::default(), SortKey::Added).remove(0).meta).unwrap();
    assert_eq!(mac.paper(p.id.clone()).unwrap().meta.abstract_text, "A new abstract.");
}

#[test]
fn an_abstract_cleared_on_purpose_is_cleared() {
    let root = tmp().join("lib");
    let lib = open(&root, "mac");
    let p = lib.add_paper(with_abstract(), None, None, None).unwrap();
    let mut m = lib.paper(p.id.clone()).unwrap().meta;
    m.abstract_text.clear();
    lib.update_meta(p.id.clone(), m).unwrap();
    assert!(lib.paper(p.id.clone()).unwrap().meta.abstract_text.is_empty());
}

#[test]
fn a_paper_added_from_a_list_entry_has_no_flag() {
    let root = tmp().join("lib");
    let lib = open(&root, "mac");
    lib.add_paper(with_abstract(), None, None, None).unwrap();
    let listed = lib.papers(PaperFilter::default(), SortKey::Added).remove(0);
    let copy = lib.add_paper(PaperMeta { doi: String::new(), title: "A copy".into(), ..listed.meta }, None, None, None).unwrap();
    let m = lib.paper(copy.id).unwrap().meta;
    assert!(!m.abstract_left_out && m.abstract_text.is_empty());
}

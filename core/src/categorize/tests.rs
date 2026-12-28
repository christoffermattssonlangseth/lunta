//! Organize on synthetic libraries: three topics that should come apart, the user's tags and
//! folders reused, papers kept away from AI left out, and an agent's proposal applied and undone.

use super::*;
use crate::model::*;
use crate::Library;
use std::sync::Arc;

fn lib() -> (tempfile::TempDir, Arc<Library>) {
    let d = tempfile::tempdir().unwrap();
    let l = Library::open(d.path().join("lib").to_string_lossy().into(), d.path().join("cache").to_string_lossy().into(), "mac".into()).unwrap();
    (d, l)
}

fn add(l: &Library, title: &str, keywords: &[&str], abs: &str) -> String {
    let m = PaperMeta { title: title.into(), keywords: keywords.iter().map(|s| s.to_string()).collect(), abstract_text: abs.into(), date: "2024".into(), authors: vec!["Ann Author".into()], ..Default::default() };
    l.add_paper(m, None, None, None).unwrap().id
}

/// Five papers on each of three topics.
fn three_topics(l: &Library) -> [Vec<String>; 3] {
    let fish = vec![
        add(l, "Zebrafish fin regeneration depends on blastema formation", &["zebrafish", "regeneration", "blastema"], "Zebrafish regrow their fins after amputation through a blastema of dedifferentiated cells."),
        add(l, "Spinal cord regeneration in zebrafish larvae", &["zebrafish", "spinal cord", "regeneration"], "After spinal cord injury zebrafish larvae regenerate axons and recover swimming."),
        add(l, "Heart regeneration in adult zebrafish by cardiomyocyte proliferation", &["zebrafish", "heart", "regeneration"], "Adult zebrafish regenerate the heart after injury as cardiomyocytes proliferate."),
        add(l, "Macrophages are required for zebrafish fin regeneration", &["zebrafish", "macrophage", "regeneration"], "Without macrophages the zebrafish fin blastema does not form and regeneration fails."),
        add(l, "Retinal regeneration from Müller glia in zebrafish", &["zebrafish", "retina", "regeneration", "Müller glia"], "Müller glia in the zebrafish retina re-enter the cell cycle and regenerate lost neurons."),
    ];
    let spatial = vec![
        add(l, "Spatial transcriptomics of the mouse brain", &["spatial transcriptomics", "mouse brain"], "We map gene expression across the mouse brain with spatial transcriptomics on tissue sections."),
        add(l, "Visium spatial transcriptomics reveals tumour microenvironments", &["spatial transcriptomics", "Visium", "tumour"], "Spatial transcriptomics with Visium maps the tumour microenvironment at near single-cell resolution."),
        add(l, "Deconvolution of spatial transcriptomics spots with single-cell references", &["spatial transcriptomics", "deconvolution"], "Spots of spatial transcriptomics mix several cells; we deconvolve them with single-cell RNA-seq references."),
        add(l, "Spatial transcriptomics of human lymph node", &["spatial transcriptomics", "lymph node"], "Spatial transcriptomics of human lymph node sections maps immune cell niches."),
        add(l, "Benchmarking spatial transcriptomics methods", &["spatial transcriptomics", "benchmark"], "We compare spatial transcriptomics methods on the same tissue sections."),
    ];
    let protein = vec![
        add(l, "Protein structure prediction with deep learning", &["protein structure prediction", "deep learning"], "A deep neural network predicts protein structure from the amino acid sequence."),
        add(l, "Highly accurate protein structure prediction with AlphaFold", &["protein structure prediction", "AlphaFold"], "AlphaFold predicts protein structure with atomic accuracy using deep learning."),
        add(l, "Language models of protein sequences predict structure", &["protein language model", "protein structure prediction"], "Protein language models trained on sequences learn protein structure."),
        add(l, "Deep learning design of protein binders", &["protein design", "deep learning"], "Deep learning designs protein binders whose predicted structure matches experiments."),
        add(l, "Protein complex structure prediction by deep learning", &["protein complex", "protein structure prediction"], "Deep learning predicts the structure of protein complexes from paired sequences."),
    ];
    [fish, spatial, protein]
}

fn sorted(mut v: Vec<String>) -> Vec<String> {
    v.sort();
    v
}

#[test]
fn three_topics_come_apart_and_always_the_same_way() {
    let (_d, l) = lib();
    let topics = three_topics(&l);
    let s = l.suggest_categories(CategorizeScope::Library, CategorizeMode::Tags);
    assert_eq!(s.papers, 15);
    assert_eq!(s.groups.len(), 3, "{:#?}", s.groups);
    for t in &topics {
        let g = s.groups.iter().find(|g| g.paper_ids.contains(&t[0])).unwrap();
        assert_eq!(sorted(g.paper_ids.clone()), sorted(t.clone()), "{g:#?}");
        assert!(!g.existing);
        assert!(g.cohesion > 0.2, "{g:#?}");
    }
    let names: Vec<String> = s.groups.iter().map(|g| g.name.to_lowercase()).collect();
    assert!(names.iter().any(|n| n.contains("zebrafish") || n.contains("regeneration")), "{names:?}");
    assert!(names.iter().any(|n| n.contains("spatial transcriptomics")), "{names:?}");
    assert!(names.iter().any(|n| n.contains("protein structure")), "{names:?}");
    // the same again
    assert_eq!(s, l.suggest_categories(CategorizeScope::Library, CategorizeMode::Tags));
}

#[test]
fn the_users_tags_and_folders_are_reused() {
    let (_d, l) = lib();
    let [fish, spatial, _] = three_topics(&l);
    l.set_tag(fish[0].clone(), "Regeneration".into(), true).unwrap();
    l.set_tag(fish[1].clone(), "Regeneration".into(), true).unwrap();
    l.set_tag(fish[2].clone(), "Regeneration".into(), true).unwrap();
    let f = l.create_collection("Spatial methods".into(), None).unwrap();
    for id in &spatial[..3] {
        l.set_membership(f.id.clone(), id.clone(), true).unwrap();
    }
    let s = l.suggest_categories(CategorizeScope::Library, CategorizeMode::Tags);
    let g = s.groups.iter().find(|g| g.paper_ids.contains(&fish[4])).unwrap();
    assert_eq!((g.name.as_str(), g.existing), ("Regeneration", true), "{g:#?}");
    assert_eq!(g.tags[0], "Regeneration");
    let g = s.groups.iter().find(|g| g.paper_ids.contains(&spatial[4])).unwrap();
    assert_eq!(g.folders[0].name, "Spatial methods", "{g:#?}");
    let s = l.suggest_categories(CategorizeScope::Library, CategorizeMode::Folders);
    let g = s.groups.iter().find(|g| g.paper_ids.contains(&spatial[4])).unwrap();
    assert_eq!((g.name.as_str(), g.existing), ("Spatial methods", true));

    // applying only adds: the tag goes on the papers without it, as the user wrote it
    let ch = l.apply_categories(vec![CategoryAdd { name: "regeneration".into(), as_folder: false, parent: None, paper_ids: fish.clone() }]).unwrap();
    assert_eq!(ch.tags.len(), 2, "{ch:?}");
    assert!(fish.iter().all(|id| l.paper(id.clone()).unwrap().tags.contains(&"Regeneration".to_string())));
    assert_eq!(l.tags(), vec!["Regeneration".to_string()]);
    // a folder with the name is reused, its other papers stay
    let ch = l.apply_categories(vec![CategoryAdd { name: "Spatial Methods".into(), as_folder: true, parent: None, paper_ids: spatial.clone() }]).unwrap();
    assert!(ch.created_folders.is_empty());
    assert_eq!(l.collections().len(), 1);
    assert_eq!(l.collections()[0].paper_count, 5);
    l.undo_tidy_change(ch).unwrap();
    assert_eq!(l.collections()[0].paper_count, 3, "undo takes back only what it added");
}

#[test]
fn a_folder_into_subfolders() {
    let (_d, l) = lib();
    let [fish, spatial, protein] = three_topics(&l);
    let top = l.create_collection("Reading".into(), None).unwrap();
    for id in fish.iter().chain(&spatial) {
        l.set_membership(top.id.clone(), id.clone(), true).unwrap();
    }
    let sub = l.create_collection("Fish".into(), Some(top.id.clone())).unwrap();
    l.set_membership(sub.id.clone(), fish[0].clone(), true).unwrap();
    l.set_membership(sub.id.clone(), fish[1].clone(), true).unwrap();
    l.set_membership(sub.id.clone(), fish[2].clone(), true).unwrap();
    let s = l.suggest_categories(CategorizeScope::Folder { id: top.id.clone() }, CategorizeMode::Subfolders);
    assert_eq!(s.papers, 10);
    assert!(s.groups.iter().all(|g| g.paper_ids.iter().all(|id| !protein.contains(id))));
    let g = s.groups.iter().find(|g| g.paper_ids.contains(&fish[4])).unwrap();
    assert_eq!((g.name.as_str(), g.existing), ("Fish", true), "{g:#?}");
    assert_eq!(g.folders[0].path, "Reading › Fish");
    let ch = l
        .apply_categories(vec![
            CategoryAdd { name: g.name.clone(), as_folder: true, parent: Some(top.id.clone()), paper_ids: g.paper_ids.clone() },
            CategoryAdd { name: "spatial transcriptomics".into(), as_folder: true, parent: Some(top.id.clone()), paper_ids: spatial.clone() },
        ])
        .unwrap();
    assert_eq!(ch.created_folders.len(), 1);
    let made = l.collections().into_iter().find(|c| c.id == ch.created_folders[0]).unwrap();
    assert_eq!((made.name.as_str(), made.parent.as_deref(), made.paper_count), ("Spatial transcriptomics", Some(top.id.as_str()), 5));
    assert_eq!(l.collections().iter().find(|c| c.id == sub.id).unwrap().paper_count, 5);
}

#[test]
fn papers_kept_away_from_ai_are_left_out() {
    let (_d, l) = lib();
    let [fish, _, _] = three_topics(&l);
    let secret = add(&l, "Confidential zebrafish fin regeneration manuscript", &["zebrafish", "regeneration"], "Zebrafish fin regeneration after amputation needs a blastema.");
    l.set_tag(secret.clone(), "Regeneration".into(), true).unwrap();
    l.set_tag(secret.clone(), "Manuscript under review".into(), true).unwrap();
    l.set_keep_from_ai(secret.clone(), true).unwrap();
    let s = l.suggest_categories(CategorizeScope::Library, CategorizeMode::Tags);
    assert_eq!((s.papers, s.kept_from_ai), (15, 1));
    assert!(s.groups.iter().all(|g| !g.paper_ids.contains(&secret)) && !s.ungrouped.contains(&secret));
    // a tag only the kept paper has fits nothing and isn't shown to the model
    assert!(s.groups.iter().all(|g| !g.tags.contains(&"Regeneration".to_string())));
    let mut groups = s.groups.clone();
    groups[0].paper_ids.push(secret.clone());
    let p = l.categorize_prompt(groups);
    assert!(!p.prompt.contains("Confidential") && !p.prompt.contains("Manuscript under review"), "{}", p.prompt);
    assert!(!l.tidy_topic_prompt(60).prompt.contains("Confidential"));
    assert!(!l.tidy_topic_prompt(60).prompt.contains("Manuscript under review"));
    // never suggested for, never changed
    assert!(l.suggest_tags(secret.clone()).is_empty());
    let ch = l.apply_categories(vec![CategoryAdd { name: "Fish".into(), as_folder: false, parent: None, paper_ids: vec![secret.clone(), fish[0].clone()] }]).unwrap();
    assert_eq!(ch.tags.len(), 1);
    assert!(!l.paper(secret.clone()).unwrap().tags.contains(&"Fish".to_string()));
    let s = l.suggest_categories(CategorizeScope::Papers { ids: vec![secret.clone()] }, CategorizeMode::Tags);
    assert_eq!((s.papers, s.kept_from_ai), (0, 1));
}

#[test]
fn suggest_tags_from_alike_papers_and_unfiled_papers_placed() {
    let (_d, l) = lib();
    let [fish, spatial, _] = three_topics(&l);
    for id in &fish[..4] {
        l.set_tag(id.clone(), "Regeneration".into(), true).unwrap();
    }
    for id in &spatial[..4] {
        l.set_tag(id.clone(), "Omics".into(), true).unwrap();
    }
    let f = l.create_collection("Spatial".into(), None).unwrap();
    for id in &spatial[..4] {
        l.set_membership(f.id.clone(), id.clone(), true).unwrap();
    }
    let new = add(&l, "Zebrafish fin regeneration needs macrophages and a blastema", &["zebrafish"], "Zebrafish regrow their fins; the blastema forms with macrophages.");
    let t = l.suggest_tags(new.clone());
    assert_eq!(t.first().map(|t| t.tag.as_str()), Some("Regeneration"), "{t:?}");
    assert!(t.iter().all(|t| t.tag != "Omics"), "{t:?}");
    // a tag named in the title
    let t = l.suggest_tags(fish[4].clone());
    assert_eq!(t[0].tag, "Regeneration");
    assert!(t[0].because.contains("title"), "{t:?}");
    // the unfiled ones (spatial[4] and the new paper, the protein papers): placed where they fit
    let s = l.suggest_categories(CategorizeScope::Unfiled, CategorizeMode::Tags);
    assert!(s.tag_placements.iter().any(|p| p.paper_id == spatial[4] && p.tag == "Omics"), "{:?}", s.tag_placements);
    assert!(s.folder_placements.iter().any(|p| p.paper_id == spatial[4] && p.folder_id == f.id), "{:?}", s.folder_placements);
    assert!(s.tag_placements.iter().all(|p| p.tag != "Omics" || spatial.contains(&p.paper_id)), "{:?}", s.tag_placements);
}

#[test]
fn the_models_names() {
    let (_d, l) = lib();
    let [fish, _, _] = three_topics(&l);
    l.set_tag(fish[0].clone(), "Regeneration".into(), true).unwrap();
    let s = l.suggest_categories(CategorizeScope::Library, CategorizeMode::Tags);
    let p = l.categorize_prompt(s.groups.clone());
    assert_eq!(p.ids.len(), s.groups.len());
    assert!(p.prompt.contains("G1: shared words:"));
    let answer = "Here you go:\nG1: **Regeneration**\nG2: Other\n3. nonsense\nG3: Protein Structure Prediction\nG9: Too far";
    let named = l.categorize_names_from_answer(p, answer.into(), s.groups.clone());
    assert_eq!(named.len(), s.groups.len());
    assert_eq!((named[0].name.as_str(), named[0].existing), ("Regeneration", true));
    assert_eq!(named[1].name, s.groups[1].name, "a vague name keeps the one it had");
    assert_eq!((named[2].name.as_str(), named[2].existing), ("Protein structure prediction", false));
}

#[test]
fn names_tidied() {
    assert_eq!(clean_name("  Spatial  Transcriptomics "), "Spatial transcriptomics");
    assert_eq!(clean_name("\"RNA-seq Analysis\""), "RNA-seq analysis");
    assert_eq!(clean_name("COVID-19"), "COVID-19");
    assert_eq!(clean_name("multiple sclerosis"), "Multiple sclerosis");
    assert_eq!(clean_name("scRNA-seq"), "scRNA-seq");
    assert_eq!(clean_name("Müller Glia"), "Müller glia");
    assert_eq!(clean_name("**Zebrafish**"), "Zebrafish");
    assert!(clean_name(&"x".repeat(100)).chars().count() <= 60);
}

#[test]
fn clustering_is_average_linkage_cut_at_the_threshold() {
    // a, b alike; c alike to b only a little; d alone
    let v = |xs: &[(u32, f32)]| {
        let mut v: Vector = xs.to_vec();
        normalize(&mut v);
        v
    };
    let vecs = vec![v(&[(0, 1.0), (1, 1.0)]), v(&[(0, 1.0), (1, 0.9), (2, 0.2)]), v(&[(2, 1.0), (3, 0.1)]), v(&[(4, 1.0)])];
    let mut c = cluster(&vecs, &[0, 1, 2, 3], 0.5);
    c.sort();
    assert_eq!(c, vec![vec![0, 1], vec![2], vec![3]]);
    let mut c = cluster(&vecs, &[0, 1, 2, 3], 0.05);
    c.sort();
    assert_eq!(c, vec![vec![0, 1, 2], vec![3]]);
    assert!(cluster(&vecs, &[], 0.1).is_empty());
}

#[test]
fn an_agents_proposal_is_applied_in_the_app_and_undone_at_once() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("lib").to_string_lossy().to_string();
    let mac = Library::open(root.clone(), d.path().join("mac").to_string_lossy().into(), "mac".into()).unwrap();
    let [fish, spatial, _] = three_topics(&mac);
    let secret = add(&mac, "Confidential zebrafish manuscript", &["zebrafish"], "");
    mac.set_keep_from_ai(secret.clone(), true).unwrap();
    mac.set_tag(fish[0].clone(), "Regeneration".into(), true).unwrap();
    let top = mac.create_collection("Reading".into(), None).unwrap();

    let agent = Library::open_for_agent(root.clone(), d.path().join("agent").to_string_lossy().into(), "agent-t".into()).unwrap();
    // the agent can't name the kept paper (it isn't there for it)
    let e = agent.propose_categories("x", vec![CategoryAdd { name: "Fish".into(), as_folder: false, parent: None, paper_ids: vec![secret.clone()] }]).unwrap_err();
    assert!(e.to_string().contains("no paper with id"), "{e}");
    // nor can a device that isn't an agent
    assert!(mac.propose_categories("x", vec![CategoryAdd { name: "Fish".into(), as_folder: false, parent: None, paper_ids: fish.clone() }]).is_err());
    let (p, n) = agent
        .propose_categories(
            "Organize the reading folder",
            vec![
                CategoryAdd { name: "regeneration".into(), as_folder: false, parent: None, paper_ids: fish.clone() },
                CategoryAdd { name: "Spatial Transcriptomics".into(), as_folder: true, parent: Some(top.id.clone()), paper_ids: spatial.clone() },
            ],
        )
        .unwrap();
    assert_eq!(n, 4 + 5, "the paper with the tag already is left out");
    assert_eq!(p.groups.len(), 2);
    assert_eq!((p.groups[0].name.as_str(), p.groups[0].is_new), ("Regeneration", false), "the user's tag as they wrote it");
    assert_eq!((p.groups[1].name.as_str(), p.groups[1].is_new, p.groups[1].parent_path.as_str()), ("Spatial transcriptomics", true, "Reading"));
    // nothing changed
    assert_eq!(mac.tags(), vec!["Regeneration".to_string()]);
    assert_eq!(mac.collections().len(), 1);
    assert!(!mac.has_agent_changes());

    // the app lists it; one of the papers is locked meanwhile, and one isn't picked
    let _ = mac.refresh();
    let waiting = mac.category_proposals();
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].id, p.id);
    mac.set_keep_from_ai(fish[1].clone(), true).unwrap();
    let w = mac.category_proposal(p.id.clone()).unwrap();
    let locked = w.groups[0].papers.iter().find(|x| x.paper_id == fish[1]).unwrap();
    assert_eq!(locked.problem, "The paper is kept away from AI");
    assert!(!locked.title.contains("zebrafish"));
    let unpicked = w.groups[1].papers[4].index;
    let only: Vec<u32> = w.groups.iter().flat_map(|g| g.papers.iter().map(|x| x.index)).filter(|&i| i != unpicked).collect();
    let out = mac.apply_category_proposal(p.id.clone(), only).unwrap();
    assert_eq!(out.applied, 3 + 4, "{out:?}");
    assert_eq!(out.skipped.len(), 1);
    assert_eq!(out.summary, "Tagged 3 papers Regeneration; made the folder Spatial transcriptomics with 4 papers.");
    assert!(!mac.paper(fish[1].clone()).unwrap().tags.contains(&"Regeneration".to_string()));
    let made = mac.collections().into_iter().find(|c| c.name == "Spatial transcriptomics").unwrap();
    assert_eq!((made.parent.as_deref(), made.paper_count), (Some(top.id.as_str()), 4));
    assert!(mac.category_proposals().is_empty());
    assert!(mac.apply_category_proposal(p.id.clone(), vec![]).is_err(), "applied once");

    // Agent Changes lists them as the agent's, one run; Undo All takes it all back
    let runs = mac.agent_changes(10).unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].agent, "agent-t");
    let r = mac.undo_agent_run(runs[0].id.clone()).unwrap();
    assert!(r.skipped.is_empty(), "{r:?}");
    assert_eq!(mac.tags(), vec!["Regeneration".to_string()]);
    assert_eq!(mac.paper(fish[0].clone()).unwrap().tags, vec!["Regeneration".to_string()], "the user's own tag stays");
    assert!(mac.collections().iter().all(|c| c.name != "Spatial transcriptomics"));
    assert_eq!(mac.collections().len(), 1);

    // rejected: nothing changes
    let (p2, _) = agent.propose_categories("again", vec![CategoryAdd { name: "Fish".into(), as_folder: false, parent: None, paper_ids: vec![fish[2].clone()] }]).unwrap();
    mac.reject_category_proposal(p2.id.clone()).unwrap();
    assert!(mac.category_proposals().is_empty());
    assert_eq!(mac.category_proposal(p2.id.clone()).unwrap().status, "rejected");
    assert!(!mac.tags().contains(&"Fish".to_string()));
    // ids that are paths read nothing
    assert!(mac.category_proposal("../ops/mac".into()).is_err());
}

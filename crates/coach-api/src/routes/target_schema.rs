//! Target-schema layer for spaCy training-data export (plan
//! `training-target-schema.md`). A run picks ONE target schema ("Variante
//! A"); the export stage derives its artifacts from that schema instead of
//! from hand-built heads. The catalog is a fixed list of trainable spaCy
//! components with their standard architectures (plus an optional probe of
//! the installed environment the UI may run separately).

use axum::Json;
use serde_json::{json, Value};

/// One trainable component of the fixed catalog. `phase` marks the plan
/// milestone the component becomes selectable in; the export chain only
/// derives artifacts for components beyond `phase >= 1`.
pub struct CatalogEntry {
    pub id: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    /// Import roles required on the source mapping (see Schicht 1).
    pub required_roles: &'static [&'static str],
    pub architectures: &'static [&'static str],
    /// Sub-form options the UI shows after picking the component
    /// (e.g. single vs multi label for textcat).
    pub options: &'static [&'static str],
    pub phase: u8,
}

pub const CATALOG: &[CatalogEntry] = &[
    CatalogEntry {
        id: "textcat",
        label: "Text Classification (textcat)",
        description: "Kategorien über das ganze Dokument; cats: {label: 0.0/1.0}",
        required_roles: &["text", "label"],
        architectures: &[
            "spacy.TextCatEnsemble.v2",
            "spacy.TextCatReduce.v1",
            "spacy.TextCatBOW.v3",
            "spacy.TextCatParametricAttention.v1",
            "spacy.TextCatCNN.v2",
        ],
        options: &["single_label", "multi_label"],
        phase: 1,
    },
    CatalogEntry {
        id: "spancat",
        label: "Span Classification (spancat)",
        description: "Spans innerhalb des Textes klassifizieren; spans: {spans_key: [[start,end,label], …]}",
        required_roles: &["text", "spans"],
        architectures: &["spacy.SpanCategorizer.v2"],
        options: &["spans_key"],
        phase: 1,
    },
    CatalogEntry {
        id: "ner",
        label: "Named Entity Recognition (ner)",
        description: "Entitäten mit Offsets; BILUO-Konvertierung im spaCy-Generate-Schritt",
        required_roles: &["text", "entities"],
        architectures: &["spacy.TransitionBasedParser.v2"],
        options: &[],
        phase: 1,
    },
    CatalogEntry {
        id: "tagger",
        label: "Part-of-Speech Tagger (tagger)",
        description: "POS-Tags pro Token",
        required_roles: &["text", "tags"],
        architectures: &["spacy.Tagger.v2"],
        options: &[],
        phase: 5,
    },
    CatalogEntry {
        id: "morphologizer",
        label: "Morphologizer",
        description: "Morphologische Merkmale + Coarse-POS pro Token",
        required_roles: &["text", "morphs"],
        architectures: &["spacy.TransitionBasedParser.v2"],
        options: &[],
        phase: 5,
    },
    CatalogEntry {
        id: "senter",
        label: "SentenceRecognizer (senter)",
        description: "Satzgrenzen pro Token (sent_starts)",
        required_roles: &["text", "sents"],
        architectures: &["spacy.SentenceRecognizer.v1"],
        options: &[],
        phase: 5,
    },
    CatalogEntry {
        id: "edit_tree_lemmatizer",
        label: "EditTreeLemmatizer",
        description: "Base forms pro Token gelernt",
        required_roles: &["text", "lemmas"],
        architectures: &["spacy.EditTreeLemmatizer.v2"],
        options: &[],
        phase: 5,
    },
    CatalogEntry {
        id: "dependency_parser",
        label: "Dependency Parser",
        description: "Dep-Relationen + Heads pro Token",
        required_roles: &["text", "deps"],
        architectures: &["spacy.TransitionBasedParser.v2"],
        options: &[],
        phase: 6,
    },
    CatalogEntry {
        id: "entity_linker",
        label: "Entity Linker",
        description: "Mentions → KnowledgeBase-IDs (braucht KB, eigenes Import-Format — Design offen)",
        required_roles: &["text", "kb_ids"],
        architectures: &["spacy.EntityLinker.v2"],
        options: &[],
        phase: 6,
    },
    CatalogEntry {
        id: "tok2vec_pretrain",
        label: "Tok2Vec Pretraining",
        description: "Rohtext, PretrainCharacters.v1 / PretrainVectors.v1",
        required_roles: &["text"],
        architectures: &["spacy.PretrainCharacters.v1", "spacy.PretrainVectors.v1"],
        options: &[],
        phase: 7,
    },
    CatalogEntry {
        id: "transformer_finetune",
        label: "Transformer Finetuning",
        description: "Rohtext + Annotationen über ein HF-Modell (benötigt spacy-transformers)",
        required_roles: &["text"],
        architectures: &["spacy-transformers.TransformerModel.v3"],
        options: &[],
        phase: 7,
    },
    // Phase 7+/v2: coreference (spacy-experimental) bleibt bewusst draußen.
];

/// Versions-Awareness (nicht Validierung): ab welcher spaCy-Version die
/// jeweilige Architektur existiert. Die UI zeigt bei älteren Versionen eine
/// Warnung — blockiert wird nie.
pub const MIN_VERSIONS: &[(&str, &str)] = &[
    ("spacy.TextCatBOW.v3", "3.7.0"),
    ("spacy.TextCatBOW.v2", "3.0.0"),
    ("spacy.TextCatEnsemble.v2", "3.0.0"),
    ("spacy.TextCatReduce.v1", "3.4.0"),
    ("spacy.TextCatParametricAttention.v1", "3.5.0"),
    ("spacy.TextCatCNN.v2", "3.0.0"),
    ("spacy.SpanCategorizer.v2", "3.0.0"),
    ("spacy.TransitionBasedParser.v2", "3.0.0"),
];

/// `GET /api/spacy-schemas` body: catalog + version compatibility table.
pub fn catalog() -> Value {
    json!({
        "components": CATALOG
            .iter()
            .map(|e| json!({
                "id": e.id,
                "label": e.label,
                "description": e.description,
                "required_roles": e.required_roles,
                "architectures": e.architectures,
                "options": e.options,
                "phase": e.phase,
            }))
            .collect::<Vec<_>>(),
        "min_versions": MIN_VERSIONS
            .iter()
            .map(|(arch, min)| json!({ "architecture": arch, "min_spacy": min }))
            .collect::<Vec<_>>(),
    })
}

/// Public catalog lookup — currently used by tests; kept as API.
#[allow(dead_code)]
pub fn entry(id: &str) -> Option<&'static CatalogEntry> {
    CATALOG.iter().find(|e| e.id == id)
}

/// Target schema as stored in the run's `export` stage config:
/// `{ "component": "textcat", "options": { "mode": "single_label" }, "architecture": "spacy.TextCatEnsemble.v2" }`
#[derive(Clone)]
pub struct TargetSchema {
    pub component: String,
    pub architecture: String,
    pub mode: String,
    pub spans_key: String,
}

pub fn parse_target(config: &Value) -> Option<TargetSchema> {
    let t = config.get("target_schema")?.as_object()?;
    let component = t.get("component")?.as_str()?.to_string();
    Some(TargetSchema {
        component,
        architecture: t
            .get("architecture")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        mode: t
            .get("options")
            .and_then(|o| o.get("mode"))
            .and_then(|v| v.as_str())
            .unwrap_or("single_label")
            .to_string(),
        spans_key: t
            .get("options")
            .and_then(|o| o.get("spans_key"))
            .and_then(|v| v.as_str())
            .unwrap_or("spans")
            .to_string(),
    })
}

/// Annotation key each token-level component reads from the export record
/// (supplied via the mapping's passthrough fields).
pub fn annotation_key(component: &str) -> Option<&'static str> {
    match component {
        "tagger" => Some("tags"),
        "morphologizer" => Some("morphs"),
        "senter" => Some("sent_starts"),
        "dependency_parser" => Some("deps"),
        "edit_tree_lemmatizer" => Some("lemmas"),
        "entity_linker" => Some("links"),
        _ => None,
    }
}

/// Heads derived from the target schema (used when a run picks a schema,
/// replacing the free-form heads list). textcat: one head over example +
/// negative + contrastive kinds; spancat/ner/token-level: one head over
/// examples (named after the component).
pub fn derive_head_specs(target: &TargetSchema) -> Value {
    match target.component.as_str() {
        "textcat" => json!([
            {
                "name": "textcat",
                "kinds": ["example", "negative", "contrastive"],
            }
        ]),
        _ => json!([{ "name": target.component.clone(), "kinds": ["example"] }]),
    }
}

/// Transform one base record ({"text", "label", …}) into the schema's
/// training-data shape (https://spacy.io/api/data-formats).
/// `all_labels` is the dataset's label vocabulary (needed for multi_label).
pub fn transform_record(
    target: &TargetSchema,
    record: &Value,
    all_labels: &[String],
) -> Option<Value> {
    let text = record.get("text").and_then(|v| v.as_str())?;
    match target.component.as_str() {
        "textcat" => {
            let label = record.get("label").and_then(|v| v.as_str()).unwrap_or("");
            if target.mode == "multi_label" {
                // Full vocabulary: 1.0 for every positive label, 0.0 elsewhere.
                // Positives come from the item's labels array (multi-label
                // annotation); the canonical single label is the fallback.
                let positives: Vec<&str> = {
                    let listed = record.get("labels").and_then(|v| v.as_array());
                    match listed {
                        Some(items) if !items.is_empty() => items
                            .iter()
                            .filter_map(|v| v.as_str())
                            .collect(),
                        _ => vec![label],
                    }
                };
                let mut cats = serde_json::Map::new();
                let neg = json!(0.0);
                let pos = json!(1.0);
                // Canonical matching: positives may be stored in any
                // representation (verbatim/kebab/snake) — they light up the
                // VOCABULARY's verbatim cat key via label_key, so a label
                // stored in a different form never silently yields 0.0.
                let positive_keys: std::collections::BTreeSet<String> = positives
                    .iter()
                    .map(|p| coach_core::model::label_key(p))
                    .collect();
                for l in all_labels {
                    let is_positive = positive_keys.contains(&coach_core::model::label_key(l));
                    cats.insert(l.clone(), if is_positive { pos.clone() } else { neg.clone() });
                }
                Some(json!({ "text": text, "cats": Value::Object(cats) }))
            } else {
                if label.is_empty() {
                    return None;
                }
                Some(json!({ "text": text, "cats": { label: 1.0 } }))
            }
        }
        "spancat" => {
            let spans = record.get("spans")?;
            Some(json!({
                "text": text,
                "spans": { target.spans_key.clone(): spans },
            }))
        }
        "ner" => {
            // The import stores annotations as spans; ner export renames the
            // key to the entities convention (offsets → BILUO happens in the
            // spaCy convert/generate step).
            let spans = record.get("spans").or_else(|| record.get("entities"))?;
            Some(json!({ "text": text, "entities": spans }))
        }
        // Token-level components: the per-token annotation arrives through
        // the mapping's passthrough fields; tokens (tokenization) travels
        // along when the source provides it.
        "tagger" | "morphologizer" | "senter" | "dependency_parser"
        | "edit_tree_lemmatizer" | "entity_linker" => {
            let key = annotation_key(&target.component)?;
            let annotation = record.get(key)?;
            let mut out = json!({ "text": text, key: annotation });
            if let Some(tokens) = record.get("tokens") {
                out["tokens"] = tokens.clone();
            }
            if let Some(heads) = record.get("heads") {
                out["heads"] = heads.clone();
            }
            // Entity-linker data also needs the KB-ids mapping — passed
            // through under its own key when present.
            if let Some(kb) = record.get("kb_ids") {
                out["kb_ids"] = kb.clone();
            }
            Some(out)
        }
        // Raw text (and optional tokenization) only — Pretraining input.
        "tok2vec_pretrain" => {
            let mut out = json!({ "text": text });
            if let Some(tokens) = record.get("tokens") {
                out["tokens"] = tokens.clone();
            }
            Some(out)
        }
        // Fine-tuning keeps annotations as the source carried them (spans/
        // entities/label), minus the curation bookkeeping.
        "transformer_finetune" => {
            let mut out = serde_json::Map::new();
            out.insert("text".into(), json!(text));
            for key in ["label", "spans", "entities", "tokens", "cats"] {
                if let Some(v) = record.get(key) {
                    if !v.is_null() {
                        out.insert(key.into(), v.clone());
                    }
                }
            }
            Some(Value::Object(out))
        }
        // v1 derives artifacts only for the three P1 components; others fall
        // back to the generic heads path.
        _ => None,
    }
}

/// Simple handler: serve the catalog as JSON.
pub async fn spacy_schemas() -> Json<Value> {
    Json(catalog())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_lists_trainable_components() {
        let cat = catalog();
        let components = cat["components"].as_array().unwrap();
        assert!(components.len() >= 11);
        assert!(entry("textcat").unwrap().architectures.contains(&"spacy.TextCatEnsemble.v2"));
        // Version compatibility table ships alongside the catalog.
        assert!(cat["min_versions"].as_array().unwrap().len() >= 8);
    }

    #[test]
    fn textcat_single_label_uses_positive_only() {
        let t = TargetSchema {
            component: "textcat".into(),
            architecture: "".into(),
            mode: "single_label".into(),
            spans_key: String::new(),
        };
        let rec = json!({"text": "Das Multimeter misst Spannung", "label": "Process"});
        let out = transform_record(&t, &rec, &["Process".to_string(), "Entity".to_string()]).unwrap();
        assert_eq!(out["cats"], json!({"Process": 1.0}));
    }

    #[test]
    fn textcat_multi_label_emits_full_vocabulary() {
        let t = TargetSchema {
            component: "textcat".into(),
            architecture: "".into(),
            mode: "multi_label".into(),
            spans_key: String::new(),
        };
        let rec = json!({"text": "Das Multimeter misst Spannung", "label": "Process"});
        let out = transform_record(&t, &rec, &["Process".to_string(), "Entity".to_string()]).unwrap();
        assert_eq!(out["cats"], json!({"Process": 1.0, "Entity": 0.0}));
    }

    #[test]
    fn textcat_multi_label_matches_mixed_representations() {
        // Canonical matching: positives stored as kebab/snake/caps still
        // light up the vocabulary's VERBATIM cat key (no silent 0.0).
        let t = TargetSchema {
            component: "textcat".into(),
            architecture: "".into(),
            mode: "multi_label".into(),
            spans_key: String::new(),
        };
        let rec = json!({
            "text": "Ein Hammer ist ein Werkzeug",
            "label": "material-entity",
            "labels": ["material-entity", "OBJECT"]
        });
        let out = transform_record(
            &t,
            &rec,
            &["Material Entity".to_string(), "Object".to_string(), "Entity".to_string()],
        )
        .unwrap();
        assert_eq!(
            out["cats"],
            json!({"Material Entity": 1.0, "Object": 1.0, "Entity": 0.0})
        );
    }

    #[test]
    fn render_cfg_follows_mode_for_exclusive_classes() {
        use crate::routes::api::render_cfg;
        let single = TargetSchema {
            component: "textcat".into(),
            architecture: "spacy.TextCatBOW.v3".into(),
            mode: "single_label".into(),
            spans_key: String::new(),
        };
        let multi = TargetSchema { mode: "multi_label".into(), ..single.clone() };
        let cfg_single = render_cfg("d", "a, b", Some(&single)).unwrap();
        let cfg_multi = render_cfg("d", "a, b", Some(&multi)).unwrap();
        assert!(cfg_single.contains("exclusive_classes = true"));
        assert!(cfg_multi.contains("exclusive_classes = false"));
        assert!(cfg_single.contains("TextCatBOW.v3"));
        // The label vocabulary feeds the header comment.
        assert!(cfg_single.contains("a, b"));
    }

    #[test]
    fn render_cfg_spancat_and_ner_differ_by_component() {
        use crate::routes::api::render_cfg;
        let mut t = TargetSchema {
            component: "spancat".into(),
            architecture: "".into(),
            mode: "single_label".into(),
            spans_key: String::new(),
        };
        let spancat = render_cfg("d", "", Some(&t)).unwrap();
        assert!(spancat.contains("spans_key = \"sc_key\""));
        assert!(spancat.contains("pipeline = [\"spancat\"]"));
        t.component = "ner".into();
        let ner = render_cfg("d", "", Some(&t)).unwrap();
        assert!(ner.contains("pipeline = [\"ner\"]"));
        assert!(ner.contains("TransitionBasedParser.v2"));
        // Not-yet-derivable components fail with a dedicated message.
        t.component = "entity_linker".into();
        assert!(render_cfg("d", "", Some(&t)).is_err());
    }

    #[test]
    fn render_cfg_covers_all_open_catalog_components() {
        use crate::routes::api::render_cfg;
        for entry in CATALOG {
            if entry.id == "entity_linker" {
                // Needs a KB; import design is intentionally pending.
                assert!(render_cfg("d", "", Some(&TargetSchema {
                    component: entry.id.into(),
                    architecture: "".into(),
                    mode: "single_label".into(),
                    spans_key: String::new(),
                })).is_err());
                continue;
            }
            let t = TargetSchema {
                component: entry.id.into(),
                architecture: entry.architectures.first().map(|s| s.to_string()).unwrap_or_default(),
                mode: "single_label".into(),
                spans_key: String::new(),
            };
            // Rendered factory names differ from the catalog ids:
            // parser factory for the dependency parser, "tok2vec" for the
            // pretraining schema, "transformer" for the HF fine-tuning.
            let factory = match entry.id {
                "dependency_parser" => "parser",
                "tok2vec_pretrain" => "tok2vec",
                "transformer_finetune" => "transformer",
                other => other,
            };
            let cfg = render_cfg("d", "", Some(&t)).unwrap();
            assert!(cfg.contains(&format!("factory = \"{factory}\"")), "missing factory for {}", entry.id);
        }
    }

    #[test]
    fn transform_record_supports_token_level_components() {
        // Tagger: per-token tags arrive via passthrough in the record.
        let t = TargetSchema {
            component: "tagger".into(),
            architecture: String::new(),
            mode: "single_label".into(),
            spans_key: String::new(),
        };
        let rec = json!({"text": "das Auto", "tags": ["DET", "NOUN"], "tokens": [1, 2]});
        let out = transform_record(&t, &rec, &[]).unwrap();
        assert_eq!(out["tags"], json!(["DET", "NOUN"]));
        assert_eq!(out["tokens"], json!([1, 2]));

        // Pretraining: raw text only.
        let t = TargetSchema {
            component: "tok2vec_pretrain".into(),
            architecture: String::new(),
            mode: "single_label".into(),
            spans_key: String::new(),
        };
        let out = transform_record(&t, &rec, &[]).unwrap();
        assert_eq!(out["text"], "das Auto");
        assert!(out.get("tags").is_none());
    }

    #[test]
    fn span_roles_flow_through_import_and_export() {
        // Import: a spans role lands verbatim on the item ...
        let out = crate::routes::import_mapping::extract_generic(
            r#"[{"text": "Muster", "marks": [[0, 3, "X"]]}]"#,
            &crate::routes::import_mapping::FieldMapping {
                text: "text".into(),
                label: None,
                spans: Some("marks".into()),
                spans_key: None,
                passthrough: vec![],
                reference_fields: vec![],
            },
            "ds-test",
        )
        .unwrap();
        assert_eq!(out.items.len(), 1);
        assert_eq!(out.items[0].input_fields.spans, Some(json!([[0, 3, "X"]])));

        // ... spancat export wraps it under the chosen spans_key ...
        let t = TargetSchema {
            component: "spancat".into(),
            architecture: "".into(),
            mode: "single_label".into(),
            spans_key: "kb".into(),
        };
        let rec = json!({"text": "Muster", "spans": [[0, 3, "X"]]});
        let spancat = transform_record(&t, &rec, &[]).unwrap();
        assert_eq!(spancat["spans"]["kb"], json!([[0, 3, "X"]]));

        // ... and ner export maps the same annotations onto "entities".
        let t2 = TargetSchema {
            component: "ner".into(),
            ..t
        };
        let ner = transform_record(&t2, &rec, &[]).unwrap();
        assert_eq!(ner["entities"], json!([[0, 3, "X"]]));
    }
}

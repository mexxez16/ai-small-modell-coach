/**
 * HelpBubble: reusable "?" circle with a hover/focus popup explaining a
 * pipeline step. Texts and examples come from helpTexts below; every entry
 * is shown verbatim, so they double as living documentation.
 */

export type HelpEntry = {
  title: string;
  body: string;
  example?: string;
};

export const helpTexts: Record<string, HelpEntry> = {
  "train-data.sources": {
    title: "What is a source?",
    body: "A source is an uploaded document (text, markdown, JSON). It is stored with its sha256 and is the basis for chunking — nothing enters the dataset without traceable provenance.",
    example: 'POST /api/sources  { name: "my-notes.txt", content: "..." }',
  },
  "train-data.chunking": {
    title: "Chunking rules",
    body: "Paragraphs suit running text, sentences fit precise small corpora, windows suit stretched-out document structures. Every chunk becomes a DataItem with provenance source#n and status raw.",
    example: "Paragraph: splits at blank lines\nSentence: splits at . ! ?\nWindow: fixed blocks with overlap",
  },
  "train-data.strategy": {
    title: "Chunking strategy",
    body: "\u201cParagraph\u201d preserves thematic blocks, \u201csentence\u201d produces single sentences (good for text classification), \u201cwindow\u201d cuts configurable character blocks with overlap.",
    example: "max_chars=600, overlap=50 → ≤600-character chunks with 50 characters of overlap",
  },
  "train-data.annotation": {
    title: "What does the AI annotation do?",
    body: "A prompt (task + allowed labels) goes to the chosen provider (OpenAI-compatible: Mistral API, Ollama, LM Studio, llama.cpp …). The response {label, reasoning} is stored as a draft; in the audit trail the actor reads ai:<provider>. Nothing is approved automatically.",
    example: 'labels: ["navigation", "termination", "help"]',
  },
  "train-data.review": {
    title: "Review workflow",
    body: "raw = draft, curated = human-screened, approved = export-ready, rejected = excluded. Select rows and use the bulk actions.",
    example: "raw → curated → approved\n             ↘ rejected",
  },
  "train-data.split": {
    title: "Train / dev / eval",
    body: "train trains the spaCy model, dev drives early stopping, eval is measured only for the final report. The conversion step distributes stratified per label with a seed.",
    example: "dev_ratio 0.2 → 80 % train, 20 % dev, shuffled per label",
  },
  "train-data.status": {
    title: "Item status",
    body: "raw freshly imported, curated screened, approved exported, rejected skipped. Only curated + approved flow into the export.",
    example: "status=approved → included in the existing JSONL export",
  },
  "train-data.create-split": {
    title: "Create split & export",
    body: "Prepares train/dev export files only — no training happens here; Finetuning consumes these exports. One click assigns the stratified split over the approved items and writes an export bundle under data/exports/<run>_v<version>_r<repeat>_<timestamp>: training files, input files, a config.json with every run setting, logs and a README.",
    example: "data/exports/text_classification/my-run_v1_r1_20250101-143000/",
  },
  "train-data.dev-ratio": {
    title: "dev ratio",
    body: "Share of approved items reserved as validation data (dev) for the Finetuning run. 0.2 = 80 % train / 20 % dev, stratified per label and seeded. Never set 0 — spaCy measures generalization on the dev set; for small datasets raise the ratio so dev contains enough items of the rare label (rule of thumb: at least 20–30 dev items).",
    example: "100 approved items, dev ratio 0.2 → 80 train / 20 dev",
  },
  "train-data.version": {
    title: "Run version",
    body: "Version of this run for the export folder naming (run_v1, run_v2 …). Raise it when the configuration changes meaningfully; every export of the same version gets an increasing repeat number (_r1, _r2 …).",
    example: "my-run_v2_r3_20250101-143000 = third export of version 2",
  },
  "train-data.export": {
    title: "Why JSONL for spaCy?",
    body: "spaCy trains from the DocBin format (.spacy). JSONL with {text, label} is the universal intermediate format and is accepted by `spacy convert`.",
    example: "spacy convert export.jsonl out/ --lang de --converter json",
  },
  "train-data.labels": {
    title: "Label schema (kebab-case)",
    body: "Labels are normalized to kebab-case (lowercase, spaces → \u201c-\u201d). That keeps a consistent label vocabulary per dataset so the text-classification heads train stably.",
    example: '"customer support tickets" → customer-support-tickets',
  },
  "train-data.providers": {
    title: "Annotation providers",
    body: "All endpoints configured in Settings as OpenAI-compatible are available (Mistral API, Ollama, LM Studio, llama.cpp, vLLM …). The dropdown stays empty until at least one provider exists in Settings.",
    example: "Settings → Providers → New provider (openai_compatible)",
  },
  "models.register": {
    title: "Register a model",
    body: "Name + path of a spaCy pipeline folder (with meta.json + config.cfg) or of an installed hub package (e.g. en_core_web_sm). Registered models appear as select options when creating runs.",
    example: "path: training/output/model-best",
  },
  "data-runs.pipeline": {
    title: "What is a data run?",
    body: "A data run is a freely configurable pipeline in six sections: (1) data source, (2) preprocessing such as chunking, (3) desired example types, (4) AI processing with an editable prompt, (5) optional human check, (6) output with tables and metrics. Every execution writes metrics and skipped rows into the run result.",
    example: "Structured file → paragraph chunking → AI annotation → review → JSONL/dataset for fine-tuning",
  },
  "processing.limit": {
    title: "Annotation limit",
    body: "Caps how many items the AI annotation processes per run — the first N "
      + "items of the imported dataset, the rest stay untouched. 0 means no "
      + "limit (all items). Use a small value (10–20) to try a new prompt or "
      + "label set cheaply, then raise it to 0 for the real run. The field is "
      + "disabled without a selected provider.",
    example: "limit 20   → first 20 items annotated, then stop\nlimit 0    → all items\nlimit 150  → first 150 of e.g. 1200 items",
  },
  "pipeline.example_types.example": {
    title: "Normal examples (export head: type.jsonl)",
    body: "The regular classification items: one text plus the label the model "
      + "should learn. This is the head most runs need — text classification "
      + "trains directly on it.",
    example: '{"text": "The pump failed on Tuesday.", "label": "failure-report"}',
  },
  "pipeline.example_types.negative": {
    title: "Negative examples (export head: relevance.jsonl)",
    body: "Items that must NOT match the label — e.g. random notes or other "
      + "domains. They teach the model where the class ends. Exported with a "
      + "flag marking them as non-examples so spaCy trains the boundary.",
    example: '{"text": "Lunch plans for the team on Friday.", "label": "failure-report"}  (must NOT match)',
  },
  "pipeline.example_types.contrastive": {
    title: "Contrastive examples (export head: relevance.jsonl)",
    body: "Borderline cases right at the decision boundary — similar to "
      + "positives but with a decisive difference. They sharpen the boundary "
      + "where the model is least certain.",
    example: '{"text": "The pump failed on Tuesday, but the sensor kept logging.", "label": "failure-report"}  (borderline)',
  },
  "pipeline.example_types.pair": {
    title: "Triplets / pairs (export head: relation.jsonl)",
    body: "Relation extraction instead of classification: subject—predicate—"
      + "object pairs cut from the text. Only meaningful together with a "
      + "relation target schema (NER or SpanCat).",
    example: '{"subject": "pump", "predicate": "failed_on", "object": "Tuesday"}',
  },
  "pipeline.example_types": {
    title: "Example types (export heads)",
    body: "The checked types become the export heads of the converted dataset. "
      + "Every type is one .jsonl file — you can combine them freely; only "
      + "checked types are converted, so the export stays clean.",
    example: (
      "example:     {\"text\": \"The pump failed on Tuesday.\", \"label\": \"failure-report\"}\n"
      + "negative:    {\"text\": \"Random meeting notes about lunch plans.\", \"label\": \"failure-report\"}  (must NOT match)\n"
      + "contrastive: {\"text\": \"The pump failed on Tuesday, but the sensor kept logging.\", \"label\": \"failure-report\"}  (borderline)\n"
      + "triplets:    {\"subject\": \"pump\", \"predicate\": \"failed_on\", \"object\": \"Tuesday\"}"
    ),
  },
  "pipeline.input": {
    title: "Choose a data source",
    body: "The source is an uploaded document. Structured JSON with 'entities' and 'relations' is decomposed; plain text needs the chunking from section 2. Sources are created in the workbench area via file upload or direct paste.",
    example: 'entities: {"term": {examples: [...], negative_examples: [...]}}',
  },
  "pipeline.preprocessing": {
    title: "Preprocessing (chunking)",
    body: "The deterministic chunker splits text reproducibly: paragraphs keep thematic blocks, sentences are ideal for text classification, the window cuts fixed blocks with overlap. No LLM needed — free and traceable.",
    example: "max_chars=600, overlap=50 → ≤600-character chunks with 50 characters of overlap",
  },
  "pipeline.output_settings": {
    title: "Example types",
    body: "Which types end up exported: examples (regular classification examples), negative (deliberately wrong / non-entity), contrastive (edge cases for comparison) and triplet pairs (subject—predicate—object) for relation extraction. The choice shapes the export heads alike.",
    example: "type.head.jsonl · relevance.head.jsonl · relation.head.jsonl",
  },
  "pipeline.processing": {
    title: "AI processing & prompt",
    body: "Any configured provider (Mistral API, Ollama, LM Studio …) can classify the items here. The prompt is fully editable: {labels} and {text} are placeholders for the label list and the item text. Results always land as drafts.",
    example: '{"label": "material-entity", "reasoning": "..."}',
  },
  "pipeline.prompt": {
    title: "Prompt placeholders",
    body: "{labels} is replaced with the allowed labels, {text} with the item text. If you leave the template empty, the built-in default prompt applies (label + short reasoning as JSON).",
    example: "Allowed labels:\n{labels}\n\nText:\n{text}",
  },
  "pipeline.curation": {
    title: "Human check",
    body: "When enabled, all AI answers stay in status raw and must be screened (raw → curated → approved, or rejected). \u201cPer example type\u201d groups the review deck by example type instead of showing everything mixed.",
    example: "raw → curated → approved\n             ↘ rejected",
  },
  "pipeline.output": {
    title: "Output of a run",
    body: "After execution, this shows per-stage metrics (added, skipped, classes) and links: the JSONL export and the workbench to screen the created items. The dataset then appears as a selectable dataset in fine-tuning runs.",
    example: "stage_0_structured_import: added=42 · stage_3_export: heads=3",
  },
};

// Alias referenced by several pages; the schema is identical.
helpTexts["pipeline.labels"] = helpTexts["train-data.labels"];

/** "?"-circle with hover/focus popup. Keyboard-accessible: focus shows the
 * panel (tab), Escape blurs; content is discoverable by screen readers via
 * aria-describedby. */
export default function HelpBubble({ helpId }: { helpId: string }) {
  const entry = helpTexts[helpId];
  if (!entry) return null;
  return (
    <span
      className="help-bubble"
      tabIndex={0}
      aria-label={`Help: ${entry.title}`}
    >
      <span className="help-bubble-trigger" aria-hidden="true">
        ?
      </span>
      <span className="help-bubble-panel" role="tooltip">
        <b>{entry.title}</b>
        <p>{entry.body}</p>
        {entry.example && <pre className="help-bubble-example">{entry.example}</pre>}
      </span>
    </span>
  );
}

/** Read-only hover popups per Example type — purpose + sample item shown as
 * a code-editor-styled block (mono, editor background, no editing). */
export function exampleTypeHelp(key: string): HelpEntry | undefined {
  return helpTexts[`pipeline.example_types.${key}`];
}

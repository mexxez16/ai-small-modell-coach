# spaCy TextCategorizer (vendored summary)
Source: https://spacy.io/api/textcategorizer (github.com/explosion/spaCy, website/docs)

A label is a category assigned to the WHOLE document/text (doc-level classification).
- single-label mode (exclusive=True): exactly one category applies per document.
- multi-label mode (exclusive=False): a document can carry several categories at once.
Labels are strings; the pipeline stores them in doc.cats as label -> score.

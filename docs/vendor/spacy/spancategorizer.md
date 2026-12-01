# spaCy SpanCategorizer (vendored summary)
Source: https://spacy.io/api/spancategorizer (github.com/explosion/spaCy, website/docs)

A label is a SPAN TYPE: a category assigned to a span of tokens within the document
(entities, phrases, relations). Spans are (start, end, label) triples; labels are strings.
Overlapping spans are allowed by default; span groups bundle non-overlapping spans.

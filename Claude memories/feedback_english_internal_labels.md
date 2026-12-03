---
name: feedback_english_internal_labels
description: The default language of every internal label, schema field name, kind description and phrasing hashed into an id is English (owner, 2026-12-01); VSF's spec does not yet state it
metadata:
  type: feedback
---

Owner, 2026-12-01, while settling the identity space's kinds: "default language for all internal labels, schema, etc. is english, don't think that's been officially stated in VSF."

**Why:** anything hashed into an id (an items kind's first phrasing, an identity-space kind's description under the person's keyed hash) must be one fixed string everywhere, and a schema's field names are read by code in every repo; one language, English, keeps them one string. Human-facing words are a different matter: those go thru ferros_lang's sixteen catalogs.

**How to apply:** write schema field names, section names, kind descriptions, `a` labels inside documents and any phrasing that becomes an id in English, and hash the English phrasing alone; a spelling change is a new kind with a one-time migration, never a second phrasing of the same kind. The VSF spec should say this; it is the owner's crate (feedback_vsf_concurrent_edits), so say it there only with his go or thru the VSF session. Related: [[feedback_no_web_encodings]], [[feedback_vsf_concurrent_edits]].

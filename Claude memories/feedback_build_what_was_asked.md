---
name: feedback_build_what_was_asked
description: never bolt another puck's or app's feature onto what the owner asked for; propose it, don't ship it
metadata:
  type: feedback
---

Build what the owner asked for, not features borrowed from elsewhere. The calendar puck (2026-12-06) shipped with the tide puck's sun and moon sky on its wedges, which also made it ask for the person's place; the owner, 2026-12-10: "I also never said it. I said calendar. Don't we have a tide puck?" It was removed (forge 7e1ff8af).

**Why:** an unasked feature costs paint time, a permission ask and the owner's attention, and duplicates what another puck already does; he never saw it (no place on the Pro), so it lived for days unnoticed.

**How to apply:** when a design wants something beyond the ask (a colouring, a data source, a permission), name it as a proposal and wait for his word; never fold it into the build. A permission a face doesn't strictly need is a red flag. Related: [[feedback_measure_before_fixing]].

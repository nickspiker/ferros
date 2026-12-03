---
name: feedback_never_edit_running_script
description: Never edit a shell script while it is running (bash reads it incrementally); the eSIM capture of 2026-12-02 lost its kernel trace that way
metadata:
  type: feedback
---

On 2026-12-02 the owner ran tools/esim-capture.sh on the Pro and I fixed its step markers in place while it ran. bash reads a script as it goes, so the running process picked up shifted lines ("ep0: command not found", "p: command not found"), repeated steps 2 to 4, and the trace it finally pulled was empty: the whole kernel-side framing of the eSIM download was lost, and only the radio log's APDU hex survived.

**Why:** a script file is not a program image; bash re-reads from its byte offset after every command, so any edit changes what the running process executes next.

**How to apply:** while a script the owner started is running, fix a copy under another name, or wait for the run to end; if the running one must change, stop it first and say so. The same holds for any script an agent runs in the background.

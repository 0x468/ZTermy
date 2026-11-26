# ADR 0154: Local copy in the transfer queue

- Status: Accepted
- Date: 2026-11-27

## Decision

Local copies use the transfer queue, but own neither a source nor
a destination SSH endpoint. The worker dispatches them before requesting any
credentials or creating a network client. The queue receives the committed
destination after a rename and retains the actual conflicted path on a new
collision.

The transfer task recovery format advances from 3 to 4. Versions 1–3 remain
readable and keep their previous direction and endpoint interpretation.
Local-copy rows are valid only in version 4 and store no SSH identity. The
paused/interrupted record retains the file paths and expected metadata, not an
offset into a temporary file. On resume or retry the worker copies from byte
zero. An older reader must refuse rather than replace a version-4 document.

The copy executor owns the temporary file and cleans it on an orderly error,
pause or cancellation. It does not scan for or delete untracked files after a
process crash. The atomic commit wins over a concurrent stop request once the
final filename has been installed.

This decision does not change the batch recovery format; directory batches
have a separate compatibility boundary.

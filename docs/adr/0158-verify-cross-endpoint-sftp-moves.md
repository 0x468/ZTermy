# ADR 0158: Verify cross-endpoint SFTP moves

- Status: Accepted
- Date: 2026-11-27

## Decision

Dragging and copying retain their existing meanings. Cutting on a remote file
list and pasting across endpoints starts a transfer batch with fixed endpoints
and paths. Each attempt is bound to the original authenticated source session
and its connection generation. Disconnecting or restarting it does not let a
different session remove the source.

The live batch supplies one receipt. It distinguishes completed writes from
skipped conflicts and records actual committed paths, including renamed
destinations. A directory is eligible only if its whole planned tree was
delivered. Cancellation is not permission to clean up; recovered jobs and
subsequent retries do not replay an earlier cleanup callback. No persisted
transfer schema changes.

The original source worker rechecks the tree. It temporarily renames one
eligible root to a unique sibling without replacing any existing entry. Then
it verifies the committed destination paths and compares regular-file
contents by streamed SHA-256 digests. This covers endpoints aliased to one
filesystem: parking the source makes an aliased destination unavailable, so
the worker rolls back rather than removing the only copy.

The cleanup worker reuses the original source client and pinned destination
provider; it may not auto-approve an unknown or changed destination host key.
It removes only the verified paths, child-first, without following final
symlinks. On verification or removal failure it tries to restore the staged
root without replacing an existing original. If rollback cannot be confirmed,
the result reports the possible recovery path. Cross-endpoint moves are not
atomic: external changes and disconnects can leave data on both ends.
Locally sourced uploads use the same receipt and verification on the source
pane's worker. Local-to-local moves first attempt a native Windows rename
without replacing or copying. Only a different-volume result schedules the
copy-and-verify path for that root; conflicts retain the source. Local staging
uses a no-replace rename in the source parent and removes only checked paths.

# ADR 0153: Recover both endpoints of an SFTP copy

- Status: Accepted

## Decision

A remote-to-remote file copy is one transfer queue task. Its source endpoint
uses the existing endpoint ID and filename encoding. The destination has its
own endpoint ID and filename encoding. The task's paths are fixed at enqueue;
changing the visible pane or switching the active terminal cannot change them.
Each connection must independently resolve credentials and verify the host key.
Recovery retains profile references, never passwords, keys, or authentication
decisions.

Transfer recovery format 3 adds the `remote-copy` direction,
`destinationEndpointId`, and `destinationFilenameEncoding`. Formats 1 and 2
still read as single-endpoint upload/download records. Unsupported or invalid
recovery files are not replaced by the queue after a failed load.

Batch recovery format 2 adds the remote-copy direction and the target profile
reference to the directory plan. Format 1 remains readable. The batch owns the
selection and destination root; each regular-file child retains both encodings
in its own transfer task record.

The executor streams through a bounded buffer into a task-specific temporary
file in the target directory. Explicit destination conflicts use the existing
queue. A new copy never opens the final target for writing. The final rename
uses the selected conflict policy; failure must not fall back to a write
directly to the final path.
When replacing an existing file over SFTP v3, the transport uses the
OpenSSH POSIX rename extension. Regular v3 rename does not carry overwrite
flags. If the server does not support the extension, replacement fails and
the existing file stays in place. Non-replacing rename remains available.

Pause keeps the task, not an assumed-valid partial. Resume and interrupted
retries restart the file; a retry removes only the task-specific regular
partial at the original target directory after conflict resolution. This
does not alter upload/download byte-level resume. Cleanup remains best-effort
when the target connection is lost.

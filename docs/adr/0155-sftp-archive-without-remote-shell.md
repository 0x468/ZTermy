# ADR 0155: Keep SFTP archive creation independent of a remote shell

- Status: Accepted
- Date: 2026-11-27

## Decision

Archive creation uses an already authenticated SFTP channel. It does not open
a PTY or a remote command channel, assume that a host has archive programs
installed, or require a login which permits commands.

The TAR writer uses the existing bounded transfer-tree planner and copies
regular file bodies in chunks, preserving relative names and empty folders.
It does not archive links or special files. It checks observed kind, size and
modification time against the plan before reading a file; it does not promise
a coherent snapshot of a tree being modified concurrently.

Stage the archive in a private local temporary file before upload. The SFTP
client owns one open file handle at a time; staging keeps the operation on one
authenticated client and bounds memory without adding concurrent connections.
This costs local disk space and downloads then uploads the data. A later
compression or packed-download operation can choose a different transport
without changing this command's guarantees.

Upload to a private temporary file beside the destination and publish via a
no-replace rename after the upload has closed. Normal cancellation and errors
attempt to remove temporary output; a lost connection may leave the remote
temporary file. Archive jobs do not change a persisted recovery schema.

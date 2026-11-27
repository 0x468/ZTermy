# ADR 0157: Opt-in packed SFTP download

- Status: Accepted
- Date: 2026-11-27

## Decision

Offer **Packed download** for a remote directory or multiple selected entries.
Both file views use the existing remote-to-local batch queue. Ordinary
downloads keep their existing SFTP-only route. No settings or recovery schema
change.

The worker discovers the exact selection with SFTP first. For eligible sibling
roots it opens an authenticated auxiliary SSH connection, reusing the source
connection parameters and host trust without opening a PTY or writing to the
interactive terminal. It requests TAR.GZ for the quoted, selected paths. This
optimization requires a compatible remote shell and tar. If the command is
unavailable before data, or the selection cannot use the packed route, reuse
the existing SFTP plan and conflict handling.

Spool the compressed stream to a bounded local temporary file. Compare every
member with the discovered paths, types, and file lengths. Reject unsafe and
unexpected entries and unpack to a temporary directory on the destination
volume. Publish selected roots with no-replace renames only after validation.
If publication stops after one or more roots succeed, retain those roots and
their completed statuses. Do not rerun the batch silently over them.

This favors many small files over high-bandwidth, few-file downloads. In a
local synthetic fixture with 96 files of 2 KiB each, the median across three
runs was 0.684 s for individual reads and 0.197 s for pack and publish; with an
artificial 4 ms delay per read or packed chunk, the medians were 15.165 s and
0.557 s. These figures do not predict real-server performance.

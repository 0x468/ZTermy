# ADR 0156: Read archive members locally and publish a new remote directory

- Status: Accepted
- Date: 2026-11-27

## Decision

Remote **Extract archive** accepts TAR, TAR.GZ/TGZ and ZIP on both terminal and
standalone SFTP views. It uses the originating SFTP connection and publishes a
new sibling folder after a complete extraction. Existing files or folders are
never merged, replaced, or removed. Closing or changing a file view does not
retarget a request.

The build pins libarchive 3.8.11 and zlib 1.4 by upstream SHA-256 and links both
statically. The reader enables only the TAR and seekable ZIP formats and the
built-in gzip filter. It uses the library's structured reader, not its disk
extractor or command-line programs. The upstream licenses and copyright
notices are embedded in both Windows executable variants, accessible in About.
Neither dependency changes the project license; neither comes from a reference
application.

An authenticated SFTP worker copies the source archive into a local temporary
file. Member filenames are never interpreted as local output paths. The reader
accepts regular files and directories, rejects links, special or encrypted
members, rejects absolute paths, traversal and colliding normalized paths,
and bounds both the number of members and expanded bytes. The remote writer
creates a private staging directory and records the entries it actually
creates. It publishes with ordinary SFTP no-replace rename. On cancellation
or failure it removes only those recorded entries and the staging directory;
lost connectivity can leave staging on the server.

The standalone local file view uses the same reader and a Windows writer that
rejects device names, trailing dots/spaces, control characters and duplicate
targets. It opens each output exclusively inside a temporary sibling folder,
then uses one no-replace same-volume rename. Both local and remote dialogs bind
the request to the original directory and only refresh that view on success.

The trade-off is downloading the archive and re-uploading the result. This
does not require an executable on the server and keeps archive processing off
the terminal, GUI and render threads. Packed download is a separate capability
with different transport and performance requirements.

"""Run the real SFTP batch test against two isolated, local-only SSH servers."""

import argparse
import tarfile
import asyncio
from io import BytesIO
import os
from pathlib import Path
import tempfile
import zipfile

import asyncssh


class NoAtomicRenameServer(asyncssh.SFTPServer):
    def posix_rename(self, oldpath, newpath):
        raise asyncssh.SFTPOpUnsupported("Atomic replacement disabled by fixture")


async def run(
    test: Path, scratch: Path, atomic_rename: bool, workspace_test: Path | None = None
) -> None:
    source = scratch / "a"
    target = scratch / "b"
    project = source / "source" / "项目"
    (project / "empty").mkdir(parents=True)
    (target / "target").mkdir(parents=True)
    (target / "target" / "drop").mkdir()
    (target / "target" / "drop" / "tree-target").mkdir()
    tree_source = source / "source" / "tree-source"
    tree_source.mkdir()
    (tree_source / "tree-child.txt").write_bytes(b"tree selection payload")
    (tree_source / "tree-move-child.txt").write_bytes(b"move an expanded child")
    (tree_source.parent / "tree-move-root.txt").write_bytes(b"move a top-level item")
    payload = bytes(range(256)) * 2700
    (project / "数据.bin").write_bytes(payload)
    (source / "source" / "readme.txt").write_bytes(b"source fixture")
    cut_root = source / "source"
    cut_destination = cut_root / "cut-destination"
    cut_destination.mkdir()
    (cut_destination / "cut-conflict.txt").write_bytes(b"original destination")
    (cut_root / "cut-conflict.txt").write_bytes(b"original source")
    (cut_root / "cut-folder").mkdir()
    (cut_root / "cut-folder" / "child.txt").write_bytes(b"folder payload")
    (cut_root / "cut-éxample.txt").write_bytes(b"file payload")
    (cut_root / "staged-move" / "empty").mkdir(parents=True)
    (cut_root / "staged-move" / "中文.bin").write_bytes(b"move only this fixture")
    (cut_root / "routed-remote.txt").write_bytes(b"remote move fixture")
    (cut_root / "routed-local.txt").write_bytes(b"local move fixture")
    (target / "target" / "readme.txt").write_bytes(b"existing destination")
    (target / "target" / "replace.txt").write_bytes(b"existing replacement target")
    (target / "target" / "notes.txt").write_bytes(b"\xef\xbb\xbforiginal note\r\n")
    binary = bytes(range(256)) * 384
    (target / "target" / "external.bin").write_bytes(binary)
    (target / "target" / "blocked.exe").write_bytes(b"fixture only; not executable")
    archive_input = target / "target" / "archive-input"
    (archive_input / "empty").mkdir(parents=True)
    long_leaf = "归档-" + "long-" * 23 + ".bin"
    (archive_input / long_leaf).write_bytes(binary)
    with tarfile.open(target / "target" / "invalid-members.tar", "w") as archive:
        for name in ("first.bin", "../out-of-fixture"):
            entry = tarfile.TarInfo(name)
            entry.size = len(binary)
            archive.addfile(entry, BytesIO(binary))
    (target / "target" / "mode.txt").write_bytes(b"mode fixture")
    (target / "target" / "mode-link").write_bytes(b"link fixture")
    (target / "occupied.txt").write_bytes(b"existing parent file")
    (target / "target" / "occupied.txt").write_bytes(b"keep source on conflict")
    (target / "target" / "move-me.txt").write_bytes(b"move without copying")
    (target / "target" / "move-to-path.txt").write_bytes(b"move to an explicit folder")
    disposable = target / "target" / "delete-fixture"
    (disposable / "nested" / "empty").mkdir(parents=True)
    (disposable / "nested" / "数据.txt").write_bytes(b"remove this fixture")
    (target / "target" / "outside-delete-fixture.txt").write_bytes(b"keep this sibling")
    (target / "target" / "delete-batch-file.txt").write_bytes(b"remove this selected sibling")
    (target / "target" / "to move").mkdir()
    (target / "target" / "to move" / "inside.txt").write_bytes(b"inside folder")
    mode_updates = []

    class ArchiveCollisionMixin:
        async def rename(self, oldpath, newpath):
            if newpath == b"/target/archive-race.tar":
                (target / "target" / "archive-race.tar").write_bytes(b"concurrent fixture file")
            if newpath == b"/target/extract-race":
                competing = target / "target" / "extract-race"
                competing.mkdir()
                (competing / "original").write_bytes(b"concurrent fixture directory")
            rename = super().rename
            try:
                return rename(oldpath, newpath)
            except PermissionError as exc:
                if (
                    os.name != "nt"
                    or getattr(exc, "winerror", None) != 5
                    or not oldpath.startswith(b"/target/.ztermy-extract-")
                ):
                    raise

            # Fresh test directories can briefly refuse Windows rename even
            # after all file handles close. Keep the same no-replace operation
            # and propagate durable permission failures.
            print("Windows fixture: retrying transient extraction staging rename")
            for delay in (0.03, 0.075):
                await asyncio.sleep(delay)
                try:
                    return rename(oldpath, newpath)
                except PermissionError as exc:
                    if getattr(exc, "winerror", None) != 5 or delay == 0.075:
                        raise

    class TrackingModeServer(ArchiveCollisionMixin, asyncssh.SFTPServer):
        def lstat(self, path):
            if path == b"/target/mode.txt":
                return asyncssh.SFTPAttrs(permissions=0o104640)
            if path == b"/target/mode-link":
                return asyncssh.SFTPAttrs(permissions=0o120777)
            return super().lstat(path)

        def setstat(self, path, attrs):
            if path in (b"/target/mode.txt", b"/target/mode-link"):
                mode_updates.append((path, attrs.permissions, attrs.uid, attrs.gid))
                return
            return super().setstat(path, attrs)

    client_key = asyncssh.generate_private_key("ssh-ed25519")
    key_path = scratch / "fixture_client_key"
    client_key.write_private_key(str(key_path))
    authorized = asyncssh.import_authorized_keys(client_key.export_public_key().decode("ascii"))
    source_key = asyncssh.generate_private_key("ssh-ed25519")
    target_key = asyncssh.generate_private_key("ssh-ed25519")

    async def listen(root, host_key, server=asyncssh.SFTPServer):
        return await asyncssh.listen(
            "127.0.0.1",
            0,
            server_host_keys=[host_key],
            authorized_client_keys=authorized,
            allow_pty=False,
            sftp_factory=lambda chan: server(chan, chroot=os.fsencode(root)),
        )

    class TrackingNoAtomicRenameServer(ArchiveCollisionMixin, NoAtomicRenameServer):
        pass

    target_server = TrackingModeServer if atomic_rename else TrackingNoAtomicRenameServer
    async with await listen(source, source_key) as left, await listen(target, target_key, target_server) as right:
        environment = dict(
            os.environ,
            ZTERMY_TEST_ISOLATED_SHELLS="1",
            ZTERMY_TEST_SFTP_DUAL_LOOPBACK="1",
            ZTERMY_LOOPBACK_CLIENT_KEY=str(key_path),
            ZTERMY_LOOPBACK_SOURCE_PORT=str(left.get_port()),
            ZTERMY_LOOPBACK_TARGET_PORT=str(right.get_port()),
            ZTERMY_LOOPBACK_SOURCE_FINGERPRINT=source_key.get_fingerprint("sha256"),
            ZTERMY_LOOPBACK_TARGET_FINGERPRINT=target_key.get_fingerprint("sha256"),
            ZTERMY_LOOPBACK_NO_ATOMIC_RENAME="0" if atomic_rename else "1",
        )
        async def check(executable: Path, function: str) -> None:
            report = scratch / f"{function}.txt"
            process = await asyncio.create_subprocess_exec(
                executable, function, "-o", f"{report},txt", env=environment
            )
            try:
                code = await asyncio.wait_for(process.wait(), timeout=45)
            except TimeoutError:
                process.kill()
                await process.wait()
                raise
            if report.exists():
                print(report.read_text(encoding="utf-8"))
            if code:
                raise SystemExit(code)

        await check(test, "copiesBetweenLoopbackSftpServers")
        if workspace_test:
            (project.parent / "readme (copy).txt").write_bytes(b"existing sibling")
            await check(workspace_test, "workspaceDropsRouteAcrossLoopbackEndpoints")

    received = target / "target"
    assert (received / "项目" / "数据.bin").read_bytes() == payload
    assert (received / "项目" / "empty").is_dir()
    assert (received / "readme.txt").read_bytes() == b"existing destination"
    assert (received / "readme-copy.txt").read_bytes() == b"source fixture"
    expected_replacement = b"source fixture" if atomic_rename else b"existing replacement target"
    assert (received / "replace.txt").read_bytes() == expected_replacement
    expected_note = "编辑后的内容\r\n".encode() if atomic_rename else b"original note\r\n"
    assert (received / "notes.txt").read_bytes() == b"\xef\xbb\xbf" + expected_note
    assert (received / "external.bin").read_bytes() == (b"Z" + binary[1:] if atomic_rename else binary)
    assert (project / "数据.bin").read_bytes() == payload
    assert not list(received.rglob("*.ztermy-part-*"))
    assert not list(received.rglob(".ztermy-edit-*"))
    assert not list(received.rglob(".ztermy-archive-*"))
    assert not list(received.rglob(".ztermy-extract-*"))
    assert not (received / "extract-invalid").exists()
    assert not (target / "out-of-fixture").exists()
    assert (received / "extract-race" / "original").read_bytes() == b"concurrent fixture directory"
    assert not (received / "cancelled.tar").exists()
    assert not (target / "outside.tar").exists()
    assert (received / "archive-race.tar").read_bytes() == b"concurrent fixture file"
    assert (received / "menu-selection.tar").read_bytes() == (received / "selection.tar").read_bytes()
    expected_names = {"archive-input", "archive-input/empty", f"archive-input/{long_leaf}", "readme.txt"}
    for name in ("selection.tar", "menu-selection.tar.gz"):
        with tarfile.open(received / name, "r:*") as archive:
            assert set(archive.getnames()) == expected_names
            assert archive.getmember("archive-input/empty").isdir()
            assert archive.extractfile(f"archive-input/{long_leaf}").read() == binary
            assert archive.extractfile("readme.txt").read() == b"existing destination"
    with zipfile.ZipFile(received / "menu-selection.zip") as archive:
        assert {name.rstrip("/") for name in archive.namelist()} == expected_names
        assert archive.getinfo("archive-input/empty/").is_dir()
        assert archive.read(f"archive-input/{long_leaf}") == binary
        assert archive.read("readme.txt") == b"existing destination"
    print("Verified all three archive formats through SFTP, with long Unicode paths and binary content.")
    assert not (cut_root / "staged-move").exists()
    assert not list(cut_root.glob(".ztermy-move-*"))
    assert (received / "staged-move" / "中文.bin").read_bytes() == b"move only this fixture"
    assert (received / "staged-move" / "empty").is_dir()
    print("Verified staged cross-endpoint move removed only its validated source tree.")
    for folder in ("extract-tar", "extract-gzip", "extract-zip"):
        unpacked = received / folder
        assert (unpacked / "archive-input" / long_leaf).read_bytes() == binary
        assert (unpacked / "archive-input" / "empty").is_dir()
        assert (unpacked / "readme.txt").read_bytes() == b"existing destination"
    print("Verified the extraction session command for all three formats, including late unsafe-member cleanup.")
    print(f"Verified the directory, collision handling, and cleanup (atomic rename: {atomic_rename}).")
    if workspace_test:
        tree_target = received / "drop" / "tree-target"
        assert (tree_target / "tree-child.txt").read_bytes() == b"tree selection payload"
        assert (tree_target / "项目" / "数据.bin").read_bytes() == payload
        assert not (tree_target / "数据.bin").exists()
        assert not (received / "drop" / "tree-child.txt").exists()
        print("Verified tree selection copied nested paths to the expanded target without duplicating covered children.")
        assert (cut_destination / "tree-move-child.txt").read_bytes() == b"move an expanded child"
        assert (cut_destination / "tree-move-root.txt").read_bytes() == b"move a top-level item"
        assert not (tree_source / "tree-move-child.txt").exists()
        assert not (tree_source.parent / "tree-move-root.txt").exists()
        print("Verified same-endpoint tree move submitted the entire mixed-level selection.")
        assert not (cut_root / "routed-remote.txt").exists()
        assert not (cut_root / "routed-local.txt").exists()
        assert (received / "drop" / "routed-remote.txt").read_bytes() == b"remote move fixture"
        assert (received / "drop" / "upload-cut.txt").read_bytes() == b"upload move fixture"
        print("Verified workspace cross-endpoint cut retained the requested destinations.")
        assert (cut_root / "cut-conflict.txt").read_bytes() == b"original source"
        assert (cut_destination / "cut-conflict.txt").read_bytes() == b"original destination"
        assert (cut_destination / "cut-folder" / "child.txt").read_bytes() == b"folder payload"
        assert (cut_destination / "cut-éxample.txt").read_bytes() == b"file payload"
        assert not (cut_root / "cut-folder").exists()
        assert not (cut_root / "cut-éxample.txt").exists()
        print("Verified same-endpoint cut moved only reported roots without overwriting a conflict.")
        assert (project.parent / "readme.txt").read_bytes() == b"source fixture"
        assert (cut_destination / "readme.txt").read_bytes() == b"source fixture"
        print("Verified cross-directory copy in one pane preserved its original.")
        assert (project.parent / "readme (copy).txt").read_bytes() == b"existing sibling"
        assert (project.parent / "readme (copy 2).txt").read_bytes() == b"source fixture"
        assert (project.parent / "项目 (copy)" / "数据.bin").read_bytes() == payload
        assert (project.parent / "项目 (copy)" / "empty").is_dir()
        assert (received / "drop" / "readme.txt").read_bytes() == b"source fixture"
        assert (received / "drop" / "upload.txt").read_bytes() == b"workspace upload"
        assert (received / "drop" / "外部 drop.txt").read_bytes() == b"explorer upload"
        assert not (received / "upload.txt").exists()
        assert not (received / "外部 drop.txt").exists()
        assert mode_updates == [(b"/target/mode.txt", 0o4600, None, None)]
        assert (target / "occupied.txt").read_bytes() == b"existing parent file"
        assert (received / "occupied.txt").read_bytes() == b"keep source on conflict"
        assert (target / "move-me.txt").read_bytes() == b"move without copying"
        assert (target / "to move" / "inside.txt").read_bytes() == b"inside folder"
        assert not (received / "move-me.txt").exists()
        assert not (received / "move-to-path.txt").exists()
        assert (received / "drop" / "move-to-path.txt").read_bytes() == b"move to an explicit folder"
        assert not (received / "delete-fixture").exists()
        assert not (received / "delete-batch-file.txt").exists()
        assert (received / "outside-delete-fixture.txt").read_bytes() == b"keep this sibling"
        assert not (received / "to move").exists()
        print("Verified workspace drops wrote to the requested remote subdirectory.")
        print("Verified SFTP permission update preserved the special bit and skipped the symlink.")
        print("Verified SFTP moved a file and directory after a conflict without replacing either copy of the conflicting file.")
        print("Verified same-folder SFTP duplicates retained the source and existing copy.")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("test_exe", type=Path)
    parser.add_argument("--workspace-test-exe", type=Path)
    options = parser.parse_args()
    executable = options.test_exe.resolve(strict=True)
    workspace = options.workspace_test_exe.resolve(strict=True) if options.workspace_test_exe else None
    with tempfile.TemporaryDirectory(prefix="sftp-dual-", dir=executable.parent) as scratch:
        asyncio.run(run(executable, Path(scratch) / "supported", True, workspace))
        asyncio.run(run(executable, Path(scratch) / "unsupported", False))


if __name__ == "__main__":
    main()

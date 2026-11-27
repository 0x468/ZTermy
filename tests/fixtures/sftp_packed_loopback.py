"""Exercise packed downloads through the production queue on a pinned loopback SSH server."""

import asyncio
from io import BytesIO
import json
import os
from pathlib import Path
import shlex
import sys
import tarfile
from tempfile import TemporaryDirectory

import asyncssh


async def run(test: Path, scratch: Path) -> None:
    modes = ("complete", "no-tar", "extra", "extra-empty")
    commands = []
    files = {"folder/data.bin": b"abc", "note": b"tail"}
    root = scratch / "remote"
    for mode in (*modes, "ordinary"):
        folder = root / "fixture" / mode
        (folder / "folder" / "empty").mkdir(parents=True)
        if mode != "extra-empty":
            for member, content in files.items():
                (folder / member).write_bytes(content)

    async def pack(process):
        args = shlex.split(process.command)
        if (
            len(args) not in (8, 9)
            or args[:3] != ["LC_ALL=C", "tar", "-C"]
            or args[3] not in [f"/fixture/{mode}" for mode in modes]
            or args[4:8] != ["-czf", "-", "--", "./folder"]
        ):
            process.exit(2)
            return
        mode = args[3].rsplit("/", 1)[-1]
        if args[8:] != ([] if mode == "extra-empty" else ["./note"]):
            process.exit(2)
            return
        commands.append(mode)
        if mode == "no-tar":
            process.exit(127)
            return
        result = BytesIO()
        with tarfile.open(fileobj=result, mode="w:gz") as archive:
            for directory in ("folder", "folder/empty"):
                entry = tarfile.TarInfo(directory)
                entry.type = tarfile.DIRTYPE
                archive.addfile(entry)
            members = {} if mode == "extra-empty" else dict(files)
            if mode in ("extra", "extra-empty"):
                members["folder/extra.bin"] = b"not selected"
            for member, content in members.items():
                entry = tarfile.TarInfo(member)
                entry.size = len(content)
                archive.addfile(entry, BytesIO(content))
        process.stdout.write(result.getvalue())
        process.exit(0)

    client = asyncssh.generate_private_key("ssh-ed25519")
    key_path = scratch / "client.key"
    client.write_private_key(str(key_path))
    authorized = asyncssh.import_authorized_keys(client.export_public_key().decode("ascii"))
    host = asyncssh.generate_private_key("ssh-ed25519")
    trust = scratch / "known_hosts.json"
    async with await asyncssh.listen(
        "127.0.0.1",
        0,
        server_host_keys=[host],
        authorized_client_keys=authorized,
        allow_pty=False,
        process_factory=pack,
        sftp_factory=lambda channel: asyncssh.SFTPServer(channel, chroot=os.fsencode(root)),
        encoding=None,
    ) as server:
        trust.write_text(json.dumps({"version": 1, "hosts": [{
            "host": "127.0.0.1",
            "port": server.get_port(),
            "algorithm": "ssh-ed25519",
            "key": host.export_public_key().decode("ascii").split()[1],
        }]}), encoding="utf-8")
        env = dict(os.environ,
                   TMP=str(scratch),
                   TEMP=str(scratch),
                   ZTERMY_PACKED_FIXTURE_PORT=str(server.get_port()),
                   ZTERMY_PACKED_FIXTURE_KEY=str(key_path),
                   ZTERMY_PACKED_FIXTURE_TRUST=str(trust))
        log = scratch / "qt-test.log"
        proc = await asyncio.create_subprocess_exec(
            test, "packedDownloadsUseExistingBatchQueue", "-o", f"{log},txt", env=env
        )
        try:
            exit_code = await asyncio.wait_for(proc.wait(), timeout=45)
        except TimeoutError:
            proc.kill()
            await proc.wait()
            raise
        if log.is_file():
            print(log.read_text(encoding="utf-8").strip())
        if exit_code != 0 or commands != list(modes):
            raise RuntimeError(f"Packed queue fixture failed: test exit={exit_code}, fixture requests={commands}")


if __name__ == "__main__":
    executable = Path(sys.argv[1]).resolve(strict=True)
    with TemporaryDirectory(prefix="packed-", dir=executable.parent) as temp:
        asyncio.run(run(executable, Path(temp)))

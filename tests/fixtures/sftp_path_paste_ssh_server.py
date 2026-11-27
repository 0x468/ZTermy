"""Capture one synthetic path insertion without starting a shell."""

import asyncio

import asyncssh


class FixtureServer(asyncssh.SSHServer):
    def begin_auth(self, username):
        return True

    def password_auth_supported(self):
        return True

    def validate_password(self, username, password):
        return username == "fixture" and password == "fixture-only"


async def main():
    verified = asyncio.Event()
    failures = []

    async def receive(process):
        try:
            if process.command:
                raise RuntimeError("The client unexpectedly requested command execution")
            process.stdout.write(b"\x1b[?2004h\x1b]133;A\x07fixture$ \x1b]133;B\x07")
            expected = b"\x1b[200~'/fixture/file name'\x1b[201~"
            paste = await asyncio.wait_for(process.stdin.readexactly(len(expected)), 8)
            if paste != expected:
                raise RuntimeError("Path was not received as a literal bracketed paste")
            try:
                extra = await asyncio.wait_for(process.stdin.read(1), 0.35)
                if extra:
                    raise RuntimeError("Unexpected byte after the path paste")
            except TimeoutError:
                pass
            print("PASTE_VERIFIED_NO_RETURN", flush=True)
            if await asyncio.wait_for(process.stdin.read(), 5):
                raise RuntimeError("Unexpected terminal input before the client stopped")
        except Exception as error:
            failures.append(error)
            process.exit(1)
        finally:
            verified.set()

    async with await asyncssh.listen(
        "127.0.0.1",
        0,
        server_factory=FixtureServer,
        server_host_keys=[asyncssh.generate_private_key("ssh-ed25519")],
        process_factory=receive,
        encoding=None,
    ) as server:
        print(server.get_port(), flush=True)
        await asyncio.wait_for(verified.wait(), 20)
        if failures:
            raise failures[0]


if __name__ == "__main__":
    asyncio.run(main())

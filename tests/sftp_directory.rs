use std::time::Duration;

use bytes::Bytes;
use russh_sftp::{
    client::{Config, SftpSession, error::Error},
    protocol::{File, Handle, Name, Packet, StatusCode, Version},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, DuplexStream, duplex},
    time::timeout,
};

struct Peer(DuplexStream);

const HANDLE: &[u8] = b"\0\xff";

impl Peer {
    async fn receive(&mut self) -> Packet {
        let mut frame = vec![0; self.0.read_u32().await.unwrap() as usize];
        self.0.read_exact(&mut frame).await.unwrap();
        Packet::try_from(&mut Bytes::from(frame)).unwrap()
    }

    async fn send(&mut self, packet: impl Into<Packet>) {
        let packet: Packet = packet.into();
        let frame = Bytes::try_from(packet).unwrap();
        self.0.write_all(&frame).await.unwrap();
    }

    async fn open(&mut self) -> Handle {
        let Packet::OpenDir(request) = self.receive().await else {
            panic!("expected OPENDIR");
        };
        Handle {
            id: request.id,
            handle: HANDLE.into(),
        }
    }

    async fn read(&mut self) -> u32 {
        let Packet::ReadDir(request) = self.receive().await else {
            panic!("expected READDIR");
        };
        request.id
    }

    async fn page(&mut self, id: u32, name: &[u8]) {
        self.send(Name {
            id,
            files: vec![File::dummy(name)],
        })
        .await;
    }

    async fn close(&mut self, pending_reads: usize, status: StatusCode) {
        let mut packet = self.receive().await;
        for _ in 0..pending_reads {
            let Packet::ReadDir(read) = packet else { break };
            self.send(Packet::error(read.id, StatusCode::Eof)).await;
            packet = self.receive().await;
        }
        let Packet::Close(request) = packet else {
            panic!("expected CLOSE, got {packet:?}");
        };
        assert_eq!(request.handle.as_bytes(), HANDLE);
        self.send(Packet::error(request.id, status)).await;
    }
}

async fn with_peer(test: impl AsyncFnOnce(&mut Peer, &SftpSession)) {
    timeout(Duration::from_secs(3), async {
        let (client, server) = duplex(4096);
        let mut peer = Peer(server);
        let config = Config {
            max_concurrent_reads: 2,
            ..Config::default()
        };
        let (session, ()) = tokio::join!(SftpSession::new_with_config(client, config), async {
            assert!(matches!(peer.receive().await, Packet::Init(_)));
            peer.send(Version::new()).await;
        });
        let session = session.unwrap();
        test(&mut peer, &session).await;
        session.close().await.unwrap();
        assert_eq!(
            peer.0.read(&mut [0]).await.unwrap(),
            0,
            "extra packet after CLOSE"
        );
    })
    .await
    .expect("directory protocol stalled");
}

#[tokio::test]
async fn cancelling_during_open_or_read_closes_the_handle_on_the_same_channel() {
    with_peer(async |peer, session| {
        // Drop the listing before returning its handle, then reuse the connection.
        let late = tokio::select! {
            _ = session.read_dir("/first") => panic!("listing completed before OPEN reply"),
            handle = peer.open() => handle,
        };
        peer.send(late).await;
        peer.close(0, StatusCode::Ok).await;

        tokio::select! {
            _ = session.read_dir("/second") => panic!("listing completed before READDIR reply"),
            _ = async {
                let handle = peer.open().await;
                peer.send(handle).await;
                peer.read().await;
            } => {}
        }
        peer.close(0, StatusCode::Ok).await;
    })
    .await;
}

#[tokio::test]
async fn an_open_reply_after_timeout_releases_its_handle_and_keeps_the_channel_usable() {
    with_peer(async |peer, session| {
        session.set_timeout(0);
        let (late, result) = tokio::join!(peer.open(), session.read_dir("/slow"));
        assert!(matches!(result, Err(Error::Timeout)));
        peer.send(late).await;
        peer.close(0, StatusCode::Ok).await;

        session.set_timeout(10);
        let (listing, ()) = tokio::join!(session.read_dir("/retry"), async {
            let handle = peer.open().await;
            peer.send(handle).await;
            let id = peer.read().await;
            peer.send(Packet::error(id, StatusCode::Eof)).await;
            peer.close(0, StatusCode::Ok).await;
        });
        assert_eq!(listing.unwrap().count(), 0);
    })
    .await;
}

#[tokio::test]
async fn out_of_order_pages_and_early_eof_keep_all_names_in_request_order() {
    with_peer(async |peer, session| {
        let (listing, ()) = tokio::join!(session.read_dir("/logs"), async {
            let handle = peer.open().await;
            peer.send(handle).await;
            for name in [b"a", b"b"] {
                let id = peer.read().await;
                peer.page(id, name).await;
            }
            // Waiting for both requests before replying also exercises pipelining.
            let third = peer.read().await;
            let fourth = peer.read().await;
            peer.page(fourth, b"\xff").await;
            peer.page(third, b"\xfe").await;
            let last = peer.read().await;
            let eof = peer.read().await;
            peer.send(Packet::error(eof, StatusCode::Eof)).await;
            peer.page(last, b"z").await;
            // With a two-request window, at most one read can follow EOF.
            peer.close(1, StatusCode::Ok).await;
        });
        let names: Vec<_> = listing
            .unwrap()
            .map(|entry| entry.file_name().into_bytes())
            .collect();
        assert_eq!(
            names,
            [b"a", b"b", b"\xfe", b"\xff", b"z"].map(|s| s.to_vec())
        );
    })
    .await;
}

#[tokio::test]
async fn read_failure_closes_the_directory_instead_of_returning_a_partial_listing() {
    with_peer(async |peer, session| {
        let (listing, ()) = tokio::join!(session.read_dir("/logs"), async {
            let handle = peer.open().await;
            peer.send(handle).await;
            let first = peer.read().await;
            peer.page(first, b"only").await;
            let next = peer.read().await;
            peer.send(Packet::error(next, StatusCode::PermissionDenied))
                .await;
            peer.close(1, StatusCode::Failure).await;
        });
        assert!(matches!(
            listing,
            Err(Error::Status(s)) if s.status_code == StatusCode::PermissionDenied
        ));
    })
    .await;
}

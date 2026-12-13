use std::{
    io::{self, ErrorKind},
    net::{Ipv4Addr, Ipv6Addr},
};

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use super::Target;

// RFC 1928. Keep domain names intact so the SSH server resolves them.
pub(super) async fn negotiate(
    socket: &mut (impl AsyncRead + AsyncWrite + Unpin),
) -> io::Result<Target> {
    let mut greeting = [0; 2];
    socket.read_exact(&mut greeting).await?;
    if greeting[0] != 5 {
        return Err(ErrorKind::InvalidData.into());
    }
    let mut list = [0; 255];
    let methods = &mut list[..greeting[1] as usize];
    socket.read_exact(methods).await?;
    if !methods.contains(&0) {
        socket.write_all(&[5, 255]).await?;
        return Err(ErrorKind::PermissionDenied.into());
    }
    socket.write_all(&[5, 0]).await?;

    let mut request = [0; 4];
    socket.read_exact(&mut request).await?;
    let host = match request {
        [5, 1, 0, 1] => Ipv4Addr::from(socket.read_u32().await?).to_string(),
        [5, 1, 0, 4] => Ipv6Addr::from(socket.read_u128().await?).to_string(),
        [5, 1, 0, 3] => {
            let len = socket.read_u8().await?;
            let domain = &mut list[..len as usize];
            socket.read_exact(domain).await?;
            match std::str::from_utf8(domain) {
                Ok(name) if !name.is_empty() && !name.contains(char::is_control) => name.to_owned(),
                _ => return reject(socket, 8).await,
            }
        }
        [5, 1, 0, _] => return reject(socket, 8).await,
        [5, _, 0, _] => return reject(socket, 7).await,
        _ => return reject(socket, 1).await,
    };
    let port = socket.read_u16().await?;
    if port == 0 {
        return reject(socket, 1).await;
    }
    Ok(Target { host, port })
}

async fn reject(socket: &mut (impl AsyncWrite + Unpin), code: u8) -> io::Result<Target> {
    reply(socket, code).await?;
    Err(ErrorKind::InvalidData.into())
}

pub(super) async fn reply(socket: &mut (impl AsyncWrite + Unpin), code: u8) -> io::Result<()> {
    // Direct TCP/IP channels do not report a bound socket address.
    socket.write_all(&[5, code, 0, 1, 0, 0, 0, 0, 0, 0]).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::duplex;

    #[tokio::test]
    async fn accepts_fragmented_requests_without_consuming_the_first_payload() {
        for (address, expected) in [
            (b"\x03\x0bapi.invalid".as_slice(), "api.invalid"),
            (
                b"\x04\x20\x01\x0d\xb8\0\0\0\0\0\0\0\0\0\0\0\x01",
                "2001:db8::1",
            ),
        ] {
            let (mut client, mut server) = duplex(4);
            let send = async {
                client.write_all(&[5, 2, 2, 0]).await.unwrap();
                assert_eq!(client.read_u16().await.unwrap(), 0x0500);
                client.write_all(&[5, 1, 0]).await.unwrap();
                client.write_all(address).await.unwrap();
                client.write_all(&[0x01, 0xbb, 0xaa]).await.unwrap();
            };
            let (_, target) = tokio::join!(send, negotiate(&mut server));
            assert_eq!(
                target.unwrap(),
                Target {
                    host: expected.into(),
                    port: 443
                }
            );
            assert_eq!(server.read_u8().await.unwrap(), 0xaa);
        }
    }

    #[tokio::test]
    async fn refuses_unsupported_authentication_and_datagram_requests() {
        let (mut client, mut server) = duplex(16);
        client.write_all(&[5, 1, 2]).await.unwrap();
        assert!(negotiate(&mut server).await.is_err());
        assert_eq!(client.read_u16().await.unwrap(), 0x05ff);

        let (mut client, mut server) = duplex(16);
        client
            .write_all(&[5, 1, 0, 5, 3, 0, 1, 0, 0, 0, 0, 0, 0])
            .await
            .unwrap();
        assert!(negotiate(&mut server).await.is_err());
        assert_eq!(client.read_u32().await.unwrap(), 0x05000507);
    }
}

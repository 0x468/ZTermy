use std::{
    collections::HashMap,
    net::IpAddr,
    sync::{Arc, Mutex},
};

use russh::{Channel, client};
use tokio::sync::mpsc;

use super::{DISCONNECTED, Transport};

const ADDRESS: &str = "127.0.0.1";

pub(in crate::ssh) struct Incoming {
    pub channel: Channel<client::Msg>,
    pub reply: client::ChannelOpenHandle,
}

// The russh handler drives every channel on the connection. It only routes
// requests. DNS, TCP connect and all data transfer run on the listener tasks.
#[derive(Clone, Default)]
pub(in crate::ssh) struct Routes(Arc<Mutex<HashMap<u32, mpsc::Sender<Incoming>>>>);

impl Routes {
    pub(in crate::ssh) fn route(
        &self,
        address: &str,
        port: u32,
        origin: &str,
        channel: Channel<client::Msg>,
        reply: client::ChannelOpenHandle,
    ) {
        // A server may override the requested bind address. Do not accept
        // non-loopback clients. Dropping an unclaimed reply rejects it.
        if address == ADDRESS
            && origin
                .parse::<IpAddr>()
                .is_ok_and(|ip| ip.to_canonical().is_loopback())
            && let Some(route) = self.0.lock().unwrap().get(&port)
        {
            let _ = route.try_send(Incoming { channel, reply });
        }
    }
}

impl Transport {
    pub(super) async fn listen_remote(
        &self,
        requested: u16,
    ) -> Result<(mpsc::Receiver<Incoming>, u16), &'static str> {
        let assigned = self
            .handle
            .tcpip_forward(ADDRESS, requested.into())
            .await
            .map_err(|error| match error {
                russh::Error::RequestDenied => "远端端口已占用或服务器禁止转发",
                _ => DISCONNECTED,
            })?;
        // A successful fixed-port request returns no port number.
        let port = if requested == 0 {
            u16::try_from(assigned)
                .ok()
                .filter(|port| *port != 0)
                .ok_or("服务器未分配有效端口")?
        } else {
            requested
        };
        let (sender, incoming) = mpsc::channel(32);
        self.routes.0.lock().unwrap().insert(port.into(), sender);
        Ok((incoming, port))
    }

    pub(super) async fn stop_remote(&self, port: u16) -> Result<(), &'static str> {
        self.routes.0.lock().unwrap().remove(&u32::from(port));
        if !self.handle.is_closed() {
            self.handle
                .cancel_tcpip_forward(ADDRESS, port.into())
                .await
                .map_err(|error| match error {
                    russh::Error::RequestDenied => "服务器未撤销监听，请断开 SSH 连接",
                    _ => DISCONNECTED,
                })?;
        }
        Ok(())
    }
}

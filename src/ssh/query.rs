use anyhow::{Result, ensure};
use russh::ChannelMsg;

use super::{Connection, wait_for_accept};

#[derive(Default)]
pub(super) struct Output {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub status: Option<u32>,
}

impl Connection {
    // Keep the entire exchange under session's channel guard. Aborting a
    // lookup must close only this channel, even during the open handshake.
    pub(super) async fn query(&self, command: String, limit: usize) -> Result<Output> {
        let mut output = Output::default();
        self.session(async |channel| {
            channel.exec(true, command).await?;
            wait_for_accept(channel, "服务器拒绝执行远端命令").await?;
            while let Some(message) = channel.wait().await {
                match message {
                    ChannelMsg::Data { data } => output.stdout.extend_from_slice(&data),
                    ChannelMsg::ExtendedData { data, .. } => output.stderr.extend_from_slice(&data),
                    ChannelMsg::ExitStatus { exit_status } => output.status = Some(exit_status),
                    ChannelMsg::Close => break,
                    _ => {}
                }
                ensure!(
                    output.stdout.len() + output.stderr.len() <= limit,
                    "远端响应过大"
                );
            }
            Ok(())
        })
        .await?;
        Ok(output)
    }
}

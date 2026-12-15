use anyhow::{Result, bail, ensure};
use bytes::{Bytes, BytesMut};
use russh::{Channel, ChannelMsg, client};

use super::INVALID;

const LIMIT: usize = 4 * 1024 * 1024;

#[derive(Default)]
pub(super) struct Lines {
    buffer: BytesMut,
    scanned: usize,
}

impl Lines {
    pub fn push(&mut self, data: &[u8]) {
        self.buffer.extend_from_slice(data);
    }

    pub fn next(&mut self) -> Result<Option<Bytes>> {
        let tail = &self.buffer[self.scanned..];
        let Some(end) = tail.iter().position(|b| *b == b'\n') else {
            self.scanned = self.buffer.len();
            ensure!(self.scanned <= LIMIT, "tmux 事件过大");
            return Ok(None);
        };
        let length = self.scanned + end;
        ensure!(length <= LIMIT, "tmux 事件过大");
        self.scanned = 0;
        let mut line = self.buffer.split_to(length + 1);
        line.truncate(length);
        Ok(Some(line.freeze()))
    }

    async fn read(&mut self, channel: &mut Channel<client::Msg>) -> Result<Bytes> {
        loop {
            if let Some(line) = self.next()? {
                return Ok(line);
            }
            match channel.wait().await {
                Some(ChannelMsg::Data { data }) => self.push(&data),
                Some(ChannelMsg::ExitStatus { exit_status: 127 }) => {
                    bail!("远端未找到 tmux，请安装后重试或清空会话名")
                }
                Some(ChannelMsg::ExitStatus { .. } | ChannelMsg::Close) | None => {
                    bail!("远端 tmux 启动失败，请检查版本和会话状态")
                }
                _ => {}
            }
        }
    }

    pub async fn reply(
        &mut self,
        channel: &mut Channel<client::Msg>,
        rows: usize,
    ) -> Result<Vec<Bytes>> {
        // Notifications before the capture are already represented by the snapshot.
        let begin = loop {
            let line = self.read(channel).await?;
            if line.starts_with(b"%begin ") {
                break line;
            }
            ensure!(!line.starts_with(b"%exit"), "tmux 会话已结束");
        };
        let marker = &begin[b"%begin ".len()..];
        let mut result = Vec::with_capacity(rows);
        let mut total = 0;
        for _ in 0..rows {
            let line = self.read(channel).await?;
            ensure!(
                line.strip_prefix(b"%error ") != Some(marker),
                "tmux 命令执行失败"
            );
            total += line.len();
            ensure!(total <= LIMIT, "tmux 屏幕快照过大");
            result.push(line);
        }
        let end = self.read(channel).await?;
        ensure!(
            end.strip_prefix(b"%end ") == Some(marker),
            "tmux 未能完成会话初始化"
        );
        Ok(result)
    }
}

pub(super) fn unescape(mut encoded: &[u8], output: &mut Vec<u8>) -> Result<()> {
    while let Some(i) = encoded.iter().position(|b| *b == b'\\') {
        output.extend_from_slice(&encoded[..i]);
        let [a @ b'0'..=b'3', b @ b'0'..=b'7', c @ b'0'..=b'7', tail @ ..] = &encoded[i + 1..]
        else {
            bail!(INVALID)
        };
        output.push((a - b'0') * 64 + (b - b'0') * 8 + (c - b'0'));
        encoded = tail;
    }
    output.extend_from_slice(encoded);
    Ok(())
}

use bytes::Bytes;
use russh::{Channel, ChannelMsg, client};
use tokio::{runtime::Handle, sync::mpsc};
use ztermy::terminal::GridSize;

use super::directory::{Change, Reports, ShellDirectory};

pub(super) enum Command {
    Input(Vec<u8>),
    Resize(GridSize),
}
pub(super) enum Output {
    Opened,
    Data(Bytes),
    Reported(Bytes, Vec<Change>),
    Directory(ShellDirectory),
    Closed(String),
}

pub(super) const OUTPUT_CAPACITY: usize = 16;
pub(super) type Channels = (mpsc::UnboundedSender<Command>, mpsc::Receiver<Output>);

pub(super) fn start(
    open: impl Future<Output = anyhow::Result<Channel<client::Msg>>> + Send + 'static,
    host: String,
    runtime: &Handle,
) -> Channels {
    let (send, mut input) = mpsc::unbounded_channel();
    let (output, receive) = mpsc::channel(OUTPUT_CAPACITY);
    runtime.spawn(async move {
        // Initial login hands us an already-open channel. Take it first so
        // the normal shutdown path closes it even if the tab just vanished.
        let opened = tokio::select! {
            biased;
            result = open => result,
            _ = output.closed() => return,
        };
        let channel = match opened {
            Ok(channel) => channel,
            Err(_) => {
                let _ = output
                    .send(Output::Closed("无法在此连接上打开新终端".into()))
                    .await;
                return;
            }
        };
        let _ = output.send(Output::Opened).await;
        let (mut read, write) = channel.split();
        let reader = async {
            let mut reports = Reports::default();
            let mut reason = "连接已断开".to_owned();
            while let Some(packet) = read.wait().await {
                match packet {
                    ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. } => {
                        let changes = reports.read(&host, &data);
                        let packet = if changes.is_empty() {
                            Output::Data(data)
                        } else {
                            Output::Reported(data, changes)
                        };
                        if output.send(packet).await.is_err() {
                            break;
                        }
                    }
                    ChannelMsg::ExitStatus { exit_status } => {
                        reason = format!("Shell 已退出 · {exit_status}")
                    }
                    ChannelMsg::ExitSignal { .. } => reason = "远端 Shell 被终止".to_owned(),
                    ChannelMsg::Close => break,
                    _ => {}
                }
            }
            reason
        };
        let writer = async {
            while let Some(command) = input.recv().await {
                let result = match command {
                    Command::Input(bytes) => write.data_bytes(bytes).await,
                    Command::Resize(size) => {
                        let (width, height) = size.raster_size();
                        write
                            .window_change(size.cols.into(), size.rows.into(), width, height)
                            .await
                    }
                };
                if result.is_err() {
                    return "无法写入远端终端".to_owned();
                }
            }
            "会话已关闭".to_owned()
        };
        let reason = tokio::select! {
            biased;
            _ = output.closed() => "会话已关闭".to_owned(),
            end = reader => end,
            end = writer => end,
        };
        drop(read);
        let _ = write.close().await;
        let _ = output.send(Output::Closed(reason)).await;
    });
    (send, receive)
}

use bytes::Bytes;
use russh::ChannelMsg;
use tokio::{runtime::Handle, sync::mpsc};
use ztermy::{
    ssh::{TerminalChannel, mux},
    terminal::GridSize,
};

use super::directory::{Change, Reports, ShellDirectory};

pub(super) enum Command {
    Input(Vec<u8>),
    Paste(String),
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
    open: impl Future<Output = anyhow::Result<TerminalChannel>> + Send + 'static,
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
        let TerminalChannel {
            channel,
            mut control,
        } = match opened {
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
        let pane = control.as_ref().map(mux::Control::pane);
        let reader = async {
            let mut reports = Reports::default();
            let mut reason = "连接已断开".to_owned();
            if let Some(control) = &mut control {
                match control.initial() {
                    Ok(data) => {
                        let _ = output.send(Output::Data(data)).await;
                    }
                    Err(error) => return error.to_string(),
                }
            }
            while let Some(packet) = read.wait().await {
                match packet {
                    ChannelMsg::ExtendedData { .. } if control.is_some() => continue,
                    ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. } => {
                        let data = if let Some(control) = &mut control {
                            match control.receive(&data) {
                                Ok(bytes) if bytes.is_empty() => continue,
                                Ok(bytes) => bytes,
                                Err(error) => return error.to_string(),
                            }
                        } else {
                            data
                        };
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
                    ChannelMsg::ExitStatus { .. } if pane.is_some() => {
                        reason = "tmux 连接已结束".to_owned()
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
                let result = match (command, pane) {
                    (Command::Input(bytes), Some(id)) => {
                        for chunk in bytes.chunks(512) {
                            if write.data_bytes(mux::input(id, chunk)).await.is_err() {
                                return "无法写入 tmux 会话".to_owned();
                            }
                        }
                        continue;
                    }
                    (Command::Resize(size), Some(_)) => write.data_bytes(mux::resize(size)).await,
                    (Command::Paste(text), Some(id)) => {
                        for command in mux::paste(id, &text) {
                            if write.data_bytes(command).await.is_err() {
                                return "无法粘贴到 tmux 会话".to_owned();
                            }
                        }
                        continue;
                    }
                    (Command::Paste(text), None) => write.data_bytes(text.into_bytes()).await,
                    (Command::Input(bytes), None) => write.data_bytes(bytes).await,
                    (Command::Resize(size), None) => {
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

use bytes::Bytes;
use russh::{Channel, ChannelMsg, client};
use tokio::{runtime::Handle, sync::mpsc};
use ztermy::terminal::GridSize;

pub(super) enum Command {
    Input(Vec<u8>),
    Resize(GridSize),
}
pub(super) enum Output {
    Data(Bytes),
    Closed(String),
}

pub(super) const OUTPUT_CAPACITY: usize = 16;
pub(super) type Channels = (mpsc::UnboundedSender<Command>, mpsc::Receiver<Output>);

pub(super) fn start(channel: Channel<client::Msg>, runtime: &Handle) -> Channels {
    let (send, mut input) = mpsc::unbounded_channel();
    let (output, receive) = mpsc::channel(OUTPUT_CAPACITY);
    let (mut read, write) = channel.split();
    runtime.spawn(async move {
        let reader = async {
            let mut reason = "连接已断开".to_owned();
            while let Some(packet) = read.wait().await {
                match packet {
                    ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. } => {
                        if output.send(Output::Data(data)).await.is_err() {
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
            let _ = write.close().await;
            "会话已关闭".to_owned()
        };
        let reason = tokio::select! { end = reader => end, end = writer => end };
        let _ = output.send(Output::Closed(reason)).await;
    });
    (send, receive)
}
